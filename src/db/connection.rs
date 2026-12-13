use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::r2d2::{self, ConnectionManager, CustomizeConnection, Pool};
use diesel::result::Error;
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

const DATABASE_FILE: &str = "appdata.sqlite";
const SET_BUSY_TIMEOUT: &str = "PRAGMA busy_timeout = 15000";
const WAL_RETRY_TIMEOUT: Duration = Duration::from_secs(15);
const WAL_RETRY_INTERVAL: Duration = Duration::from_millis(100);

pub type DbPool = Pool<ConnectionManager<SqliteConnection>>;

/// Connection customizer to configure SQLite for concurrent access
#[derive(Debug, Clone, Copy)]
struct SqliteConnectionCustomizer;

impl CustomizeConnection<SqliteConnection, diesel::r2d2::Error> for SqliteConnectionCustomizer {
    fn on_acquire(&self, conn: &mut SqliteConnection) -> Result<(), diesel::r2d2::Error> {
        use diesel::sql_query;

        sql_query(SET_BUSY_TIMEOUT)
            .execute(conn)
            .map_err(diesel::r2d2::Error::QueryError)?;

        // Use NORMAL synchronous mode for better performance
        // Still safe with WAL mode, provides good balance of safety and speed
        sql_query("PRAGMA synchronous = NORMAL")
            .execute(conn)
            .map_err(diesel::r2d2::Error::QueryError)?;

        // Store temp tables in memory for better performance
        sql_query("PRAGMA temp_store = MEMORY")
            .execute(conn)
            .map_err(diesel::r2d2::Error::QueryError)?;

        // Enable foreign keys (best practice)
        sql_query("PRAGMA foreign_keys = ON")
            .execute(conn)
            .map_err(diesel::r2d2::Error::QueryError)?;

        Ok(())
    }
}

/// Connects to the SQLite database and sets up the schema if needed.
///
/// This function:
/// - Connects to the SQLite database file `appdata.sqlite`
/// - Creates the database file if it doesn't exist
/// - Creates all necessary tables based on the entity definitions
/// - Creates indexes as specified in the data model
///
/// # Returns
///
/// Returns a connection pool if successful, or an error if connection/setup fails.
pub fn connect() -> Result<DbPool, Box<dyn std::error::Error>> {
    let db_path = Path::new(DATABASE_FILE);

    // Check if database file exists, log accordingly
    if db_path.exists() {
        log::info!("Database file '{}' exists, connecting...", DATABASE_FILE);
    } else {
        log::info!(
            "Database file '{}' does not exist, will be created...",
            DATABASE_FILE
        );
    }

    let pool = open_pool(DATABASE_FILE)?;
    log::info!(
        "Connected to database '{}' with WAL mode enabled",
        DATABASE_FILE
    );
    Ok(pool)
}

fn open_pool(database_url: &str) -> Result<DbPool, Box<dyn std::error::Error>> {
    let mut conn = SqliteConnection::establish(database_url)?;
    // WAL persists in the database. Configure it before creating pool connections.
    enable_wal(&mut conn)?;
    diesel::sql_query(SET_BUSY_TIMEOUT).execute(&mut conn)?;
    remove_legacy_sourcebans(&mut conn)?;
    setup_schema(&mut conn)?;

    let manager = ConnectionManager::<SqliteConnection>::new(database_url);

    // Keep the startup connection open until the pool is ready to avoid a last-close checkpoint.
    Ok(r2d2::Pool::builder()
        .max_size(10)
        .min_idle(Some(2))
        .connection_timeout(Duration::from_secs(30))
        .connection_customizer(Box::new(SqliteConnectionCustomizer))
        .build(manager)?)
}

fn enable_wal(conn: &mut SqliteConnection) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(QueryableByName)]
    struct JournalMode {
        #[diesel(sql_type = diesel::sql_types::Text)]
        journal_mode: String,
    }

    // SQLite can skip the busy handler when switching journal modes.
    let deadline = Instant::now() + WAL_RETRY_TIMEOUT;
    loop {
        match diesel::sql_query("PRAGMA journal_mode = WAL").get_result::<JournalMode>(conn) {
            Ok(mode) if mode.journal_mode == "wal" => return Ok(()),
            Ok(mode) => {
                return Err(format!(
                    "Could not enable WAL. Journal mode is {}.",
                    mode.journal_mode
                )
                .into());
            }
            // Diesel exposes SQLite's busy and locked errors through their messages.
            Err(Error::DatabaseError(_, info))
                if (info.message() == "database is locked"
                    || info.message().starts_with("database table is locked"))
                    && Instant::now() < deadline =>
            {
                thread::sleep(
                    WAL_RETRY_INTERVAL.min(deadline.saturating_duration_since(Instant::now())),
                );
            }
            Err(error) => return Err(format!("Could not enable WAL: {error}").into()),
        }
    }
}

/// Remove the obsolete cache and reclaim its pages once, outside a transaction.
/// A pending marker survives interruption between committing cleanup and VACUUM.
fn remove_legacy_sourcebans(conn: &mut SqliteConnection) -> QueryResult<()> {
    #[derive(QueryableByName)]
    struct MigrationStatus {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        completed: i64,
    }
    diesel::sql_query(
        "CREATE TABLE IF NOT EXISTS app_migrations (
            name TEXT PRIMARY KEY NOT NULL,
            completed INTEGER NOT NULL
        )",
    )
    .execute(conn)?;
    let completed = diesel::sql_query(
        "SELECT completed FROM app_migrations WHERE name = 'remove_legacy_sourcebans'",
    )
    .get_result::<MigrationStatus>(conn)
    .optional()?;
    if completed.as_ref().is_some_and(|row| row.completed == 1) {
        return Ok(());
    }

    let needs_compaction = has_legacy_sourcebans_cache(conn)? || completed.is_some();
    drop_legacy_sourcebans_cache(conn)?;
    if needs_compaction {
        log::info!("Compacting database after legacy SourceBans cleanup...");
        diesel::sql_query("VACUUM").execute(conn)?;
        // Return the WAL's reclaimed pages to disk as well.
        diesel::sql_query("PRAGMA wal_checkpoint(TRUNCATE)").execute(conn)?;
    }
    diesel::sql_query(
        "UPDATE app_migrations SET completed = 1 WHERE name = 'remove_legacy_sourcebans'",
    )
    .execute(conn)?;
    Ok(())
}

fn has_legacy_sourcebans_cache(conn: &mut SqliteConnection) -> QueryResult<bool> {
    use diesel::{dsl::sql, select, sql_types::Bool};

    select(sql::<Bool>(
        "EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table'
            AND name IN ('bans', 'ban_sources')) OR
         EXISTS(SELECT 1 FROM pragma_table_info('account') WHERE name = 'reputation_fetched')",
    ))
    .get_result(conn)
}

fn drop_legacy_sourcebans_cache(conn: &mut SqliteConnection) -> QueryResult<()> {
    use diesel::{dsl::sql, select, sql_types::Bool};

    conn.transaction(|conn| {
        diesel::sql_query("DROP TABLE IF EXISTS bans").execute(conn)?;
        diesel::sql_query("DROP TABLE IF EXISTS ban_sources").execute(conn)?;
        let has_reputation_fetched = select(sql::<Bool>(
            "EXISTS(SELECT 1 FROM pragma_table_info('account') WHERE name = 'reputation_fetched')",
        ))
        .get_result(conn)?;
        if has_reputation_fetched {
            diesel::sql_query("ALTER TABLE account DROP COLUMN reputation_fetched").execute(conn)?;
        }
        diesel::sql_query(
            "INSERT OR IGNORE INTO app_migrations (name, completed) VALUES ('remove_legacy_sourcebans', 0)",
        )
        .execute(conn)?;
        Ok(())
    })
}

/// Creates the database schema and upgrades tables from older installations.
pub(crate) fn setup_schema(conn: &mut SqliteConnection) -> Result<(), Box<dyn std::error::Error>> {
    create_tables(conn)?;
    migrate_account_columns(conn)?;
    migrate_comment_avatars(conn)?;

    if let Err(error) = migrate_playtime_minutes(conn) {
        log::error!("Playtime table migration failed: {error}");
    }

    create_indexes(conn)?;
    log::info!("Database schema setup completed");
    Ok(())
}

fn create_tables(conn: &mut SqliteConnection) -> QueryResult<()> {
    // Steam bans can be stored before the corresponding account is cached.
    conn.batch_execute(
        "CREATE TABLE IF NOT EXISTS manually_added_players (
            steam_id INTEGER PRIMARY KEY NOT NULL
         );

         CREATE TABLE IF NOT EXISTS account (
            steam_id INTEGER PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            created_date INTEGER,
            avatar_thumb_url TEXT NOT NULL,
            avatar_full_url TEXT NOT NULL,
            public_profile INTEGER NOT NULL,
            last_updated INTEGER NOT NULL,
            friends_fetched INTEGER,
            comments_fetched INTEGER,
            playtimes_fetched INTEGER
         );

         CREATE TABLE IF NOT EXISTS friendship (
            steam_id INTEGER NOT NULL,
            friend_steam_id INTEGER NOT NULL,
            friend_name TEXT NOT NULL,
            friend_date INTEGER NOT NULL,
            unfriend_date INTEGER,
            PRIMARY KEY (steam_id, friend_steam_id)
         );

         CREATE TABLE IF NOT EXISTS friendship_removal (
            steam_id INTEGER NOT NULL,
            friend_steam_id INTEGER NOT NULL,
            observed_at INTEGER NOT NULL,
            PRIMARY KEY (steam_id, friend_steam_id, observed_at)
         );

         INSERT OR IGNORE INTO friendship_removal (steam_id, friend_steam_id, observed_at)
         SELECT min(steam_id, friend_steam_id), max(steam_id, friend_steam_id), unfriend_date
         FROM friendship WHERE unfriend_date IS NOT NULL;

         CREATE TABLE IF NOT EXISTS comments (
            id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
            steam_id INTEGER NOT NULL,
            writer_steam_id INTEGER NOT NULL,
            writer_name TEXT NOT NULL,
            comment TEXT NOT NULL,
            created_date INTEGER NOT NULL,
            deleted_date INTEGER
         );

         CREATE TABLE IF NOT EXISTS playtime (
            steam_id INTEGER NOT NULL,
            game TEXT NOT NULL,
            play_minutes INTEGER,
            last_updated INTEGER NOT NULL,
            PRIMARY KEY (steam_id, game)
         );

         CREATE TABLE IF NOT EXISTS steam_bans (
            steam_id INTEGER PRIMARY KEY NOT NULL,
            community_banned INTEGER NOT NULL,
            vac_banned INTEGER NOT NULL,
            number_of_vac_bans INTEGER NOT NULL,
            days_since_last_ban INTEGER NOT NULL,
            number_of_game_bans INTEGER NOT NULL,
            economy_ban TEXT NOT NULL
         );",
    )
}

fn migrate_account_columns(conn: &mut SqliteConnection) -> QueryResult<()> {
    // Add steam_bans_last_fetched column if it doesn't exist (for existing databases)
    diesel::sql_query("ALTER TABLE account ADD COLUMN steam_bans_last_fetched INTEGER")
        .execute(conn)
        .ok(); // Ignore error if column already exists

    conn.immediate_transaction(|conn| {
        use diesel::{
            dsl::{select, sql},
            sql_types::Bool,
        };

        let exists = select(sql::<Bool>(
            "EXISTS(SELECT 1 FROM pragma_table_info('account') WHERE name = 'name_from_server')",
        ))
        .get_result::<bool>(conn)?;
        if !exists {
            diesel::sql_query(
                "ALTER TABLE account ADD COLUMN name_from_server INTEGER NOT NULL DEFAULT 0",
            )
            .execute(conn)?;
        }
        Ok::<(), diesel::result::Error>(())
    })
}

/// SQLite requires a table rebuild to remove the NOT NULL constraint.
fn migrate_playtime_minutes(conn: &mut SqliteConnection) -> QueryResult<()> {
    #[derive(QueryableByName)]
    struct ColumnInfo {
        #[diesel(sql_type = diesel::sql_types::Integer, column_name = "notnull")]
        notnull: i32,
    }

    conn.immediate_transaction(|conn| {
        let column_info = diesel::sql_query(
            "SELECT \"notnull\" FROM pragma_table_info('playtime') WHERE name = 'play_minutes'",
        )
        .get_result::<ColumnInfo>(conn);

        match column_info {
            Ok(info) if info.notnull == 0 => return Ok(()),
            Ok(_) => {}
            Err(error) => log::warn!("PRAGMA check failed: {error}, assuming migration needed"),
        }

        log::info!("Migrating playtime table to support NULL play_minutes...");
        // Zero in the old schema represents unknown playtime.
        conn.batch_execute(
            "CREATE TABLE playtime_new (
                steam_id INTEGER NOT NULL,
                game TEXT NOT NULL,
                play_minutes INTEGER,
                last_updated INTEGER NOT NULL,
                PRIMARY KEY (steam_id, game)
             );
             INSERT INTO playtime_new (steam_id, game, play_minutes, last_updated)
             SELECT steam_id, game, NULLIF(play_minutes, 0), last_updated FROM playtime;
             DROP TABLE playtime;
             ALTER TABLE playtime_new RENAME TO playtime;",
        )
    })
}

fn create_indexes(conn: &mut SqliteConnection) -> QueryResult<()> {
    conn.batch_execute(
        "CREATE INDEX IF NOT EXISTS idx_friendship_steam_id ON friendship(steam_id);
         CREATE INDEX IF NOT EXISTS idx_friendship_friend_steam_id ON friendship(friend_steam_id);
         CREATE INDEX IF NOT EXISTS idx_comments_steam_id ON comments(steam_id);
         CREATE INDEX IF NOT EXISTS idx_comments_writer_steam_id ON comments(writer_steam_id);
         CREATE INDEX IF NOT EXISTS idx_comments_created_date ON comments(created_date);
         CREATE INDEX IF NOT EXISTS idx_playtime_steam_id ON playtime(steam_id);
         CREATE INDEX IF NOT EXISTS idx_playtime_game ON playtime(game);
         CREATE INDEX IF NOT EXISTS idx_steam_bans_steam_id ON steam_bans(steam_id);",
    )
}

/// Add thumbnail storage without discarding comments from existing installations.
fn migrate_comment_avatars(conn: &mut SqliteConnection) -> QueryResult<()> {
    #[derive(QueryableByName)]
    struct Column {
        #[diesel(sql_type = diesel::sql_types::Text)]
        name: String,
    }
    let columns = diesel::sql_query("PRAGMA table_info(comments)").load::<Column>(conn)?;
    if !columns
        .iter()
        .any(|column| column.name == "writer_avatar_thumb")
    {
        diesel::sql_query(
            "ALTER TABLE comments ADD COLUMN writer_avatar_thumb TEXT NOT NULL DEFAULT ''",
        )
        .execute(conn)?;
    }
    Ok(())
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    use diesel::{dsl::sql, sql_types::Bool};

    #[test]
    fn startup_retries_wal_setup_until_another_connection_releases_its_lock() {
        let path = std::env::temp_dir().join(format!(
            "tf2monitor-startup-lock-{}.sqlite",
            std::process::id()
        ));
        let database_url = path.to_str().unwrap();
        let mut blocker = SqliteConnection::establish(database_url).unwrap();
        blocker
            .batch_execute("PRAGMA journal_mode = DELETE; BEGIN IMMEDIATE;")
            .unwrap();
        let mut conn = SqliteConnection::establish(database_url).unwrap();

        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            blocker.batch_execute("ROLLBACK").unwrap();
        });
        // Exercise the startup retry on its own connection, without pool workers
        // that can still hold the database open during cleanup on Windows.
        let wal_setup = enable_wal(&mut conn);
        release.join().unwrap();
        wal_setup.unwrap();
        let uses_wal = diesel::select(sql::<Bool>(
            "(SELECT journal_mode = 'wal' FROM pragma_journal_mode)",
        ))
        .get_result::<bool>(&mut conn)
        .unwrap();
        assert!(uses_wal);

        drop(conn);
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(test)]
mod playtime_migration_tests {
    use super::*;
    use crate::db::schema::playtime;

    #[test]
    fn setup_schema_migrates_legacy_playtime_and_can_run_again() {
        let mut conn = SqliteConnection::establish(":memory:").unwrap();
        conn.batch_execute(
            "CREATE TABLE playtime (
                steam_id INTEGER NOT NULL,
                game TEXT NOT NULL,
                play_minutes INTEGER NOT NULL,
                last_updated INTEGER NOT NULL,
                PRIMARY KEY (steam_id, game)
             );
             INSERT INTO playtime VALUES (1, 'TF2', 0, 100), (2, 'TF2', 42, 200);",
        )
        .unwrap();

        setup_schema(&mut conn).unwrap();
        setup_schema(&mut conn).unwrap();

        let rows = playtime::table
            .order(playtime::steam_id)
            .load::<(i64, String, Option<i64>, i64)>(&mut conn)
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (1, "TF2".into(), None, 100),
                (2, "TF2".into(), Some(42), 200)
            ]
        );
    }
}

#[cfg(test)]
mod comment_avatar_tests {
    use super::*;
    use crate::db::{entities::NewComment, queries};

    #[test]
    fn avatar_migration_preserves_comments_and_backfills_cached_authors() {
        let mut conn = SqliteConnection::establish(":memory:").unwrap();
        diesel::sql_query(
            "CREATE TABLE comments (
            id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
            steam_id INTEGER NOT NULL, writer_steam_id INTEGER NOT NULL,
            writer_name TEXT NOT NULL, comment TEXT NOT NULL,
            created_date INTEGER NOT NULL, deleted_date INTEGER
        )",
        )
        .execute(&mut conn)
        .unwrap();
        diesel::sql_query(
            "INSERT INTO comments (steam_id, writer_steam_id, writer_name, comment, created_date)
            VALUES (1, 2, 'Author', 'Cached comment', 100)",
        )
        .execute(&mut conn)
        .unwrap();
        migrate_comment_avatars(&mut conn).unwrap();
        migrate_comment_avatars(&mut conn).unwrap();
        let cached = queries::get_active_comments_for_account(&mut conn, 1).unwrap();
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].comment, "Cached comment");
        assert!(cached[0].writer_avatar_thumb.is_empty());

        queries::insert_comment(
            &mut conn,
            NewComment {
                steam_id: 3,
                writer_steam_id: 2,
                writer_name: "Author".into(),
                writer_avatar_thumb: "https://example.com/avatar.jpg".into(),
                comment: "New comment".into(),
                created_date: 200,
                deleted_date: None,
            },
        )
        .unwrap();
        let cached = queries::get_active_comments_for_account(&mut conn, 1).unwrap();
        assert_eq!(cached.len(), 1);
        assert_eq!(
            cached[0].writer_avatar_thumb,
            "https://example.com/avatar.jpg"
        );
        let fresh = queries::get_active_comments_for_account(&mut conn, 3).unwrap();
        assert_eq!(fresh[0].writer_avatar_thumb, cached[0].writer_avatar_thumb);
    }
}

#[cfg(test)]
mod legacy_sourcebans_tests {
    use super::*;

    #[derive(Debug, PartialEq, QueryableByName)]
    struct Value {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        value: i64,
    }

    fn value(conn: &mut SqliteConnection, sql: &str) -> i64 {
        diesel::sql_query(sql)
            .get_result::<Value>(conn)
            .unwrap()
            .value
    }

    #[test]
    fn cleanup_preserves_other_data_compacts_and_only_runs_once() {
        let path =
            std::env::temp_dir().join(format!("tf2monitor-cleanup-{}.sqlite", std::process::id()));
        let mut conn = SqliteConnection::establish(path.to_str().unwrap()).unwrap();
        conn.batch_execute(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE account (steam_id INTEGER PRIMARY KEY, name TEXT, reputation_fetched INTEGER);
             INSERT INTO account VALUES (1, 'Player', 100);
             CREATE TABLE bans (payload BLOB);
             INSERT INTO bans VALUES (zeroblob(1048576));
             CREATE TABLE ban_sources (name TEXT);
             INSERT INTO ban_sources VALUES ('legacy');
             CREATE TABLE steam_bans (steam_id INTEGER PRIMARY KEY);
             INSERT INTO steam_bans VALUES (1);
             CREATE TABLE player_flags (steam_id INTEGER PRIMARY KEY);
             INSERT INTO player_flags VALUES (1);"
        ).unwrap();
        let before = value(
            &mut conn,
            "SELECT page_count AS value FROM pragma_page_count",
        );
        remove_legacy_sourcebans(&mut conn).unwrap();
        let after = value(
            &mut conn,
            "SELECT page_count AS value FROM pragma_page_count",
        );
        assert!(after < before);
        assert_eq!(
            value(
                &mut conn,
                "SELECT count(*) AS value FROM sqlite_master WHERE name IN ('bans', 'ban_sources')"
            ),
            0
        );
        assert_eq!(
            value(
                &mut conn,
                "SELECT count(*) AS value FROM pragma_table_info('account') WHERE name = 'reputation_fetched'"
            ),
            0
        );
        assert_eq!(
            value(
                &mut conn,
                "SELECT count(*) AS value FROM account WHERE steam_id = 1 AND name = 'Player'"
            ),
            1
        );
        assert_eq!(
            value(&mut conn, "SELECT count(*) AS value FROM steam_bans"),
            1
        );
        assert_eq!(
            value(&mut conn, "SELECT count(*) AS value FROM player_flags"),
            1
        );
        // Free pages added after migration must survive the second call (no VACUUM).
        conn.batch_execute("CREATE TABLE scratch (payload BLOB); INSERT INTO scratch VALUES (zeroblob(1048576)); DROP TABLE scratch;").unwrap();
        let free = value(
            &mut conn,
            "SELECT freelist_count AS value FROM pragma_freelist_count",
        );
        assert!(free > 0);
        remove_legacy_sourcebans(&mut conn).unwrap();
        assert_eq!(
            value(
                &mut conn,
                "SELECT freelist_count AS value FROM pragma_freelist_count"
            ),
            free
        );
        assert_eq!(
            value(
                &mut conn,
                "SELECT count(*) AS value FROM pragma_integrity_check WHERE integrity_check != 'ok'"
            ),
            0
        );
        drop(conn);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn cleanup_retries_pending_compaction_and_supports_fresh_databases() {
        let mut conn = SqliteConnection::establish(":memory:").unwrap();
        remove_legacy_sourcebans(&mut conn).unwrap();
        setup_schema(&mut conn).unwrap();
        assert_eq!(
            value(
                &mut conn,
                "SELECT count(*) AS value FROM pragma_table_info('account') WHERE name = 'reputation_fetched'"
            ),
            0
        );
        conn.batch_execute("UPDATE app_migrations SET completed = 0;")
            .unwrap();
        remove_legacy_sourcebans(&mut conn).unwrap();
        assert_eq!(
            value(
                &mut conn,
                "SELECT completed AS value FROM app_migrations WHERE name = 'remove_legacy_sourcebans'"
            ),
            1
        );
    }
}
