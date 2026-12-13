use diesel::prelude::*;
use std::collections::{HashMap, HashSet};

use super::entities::{
    Account, Comment, Friendship, Game, NewAccount, NewComment, NewFriendship, NewPlaytime,
    NewSteamBan,
};
use super::schema::{
    account, comments, friendship, friendship_removal, manually_added_players, playtime, steam_bans,
};
use crate::{models::steamid::SteamID, tf2::lobby::friendships::KnownFriend};

/// Get all friendships for a given steam_id.
///
/// This function handles both direct and reverse friendships:
/// - Direct: Where the account has the given steam_id as the first key in the composite PK
///   (i.e., where steam_id = given_steam_id). In these results, `friend_steam_id` is the friend.
/// - Reverse: Where other accounts have the given steam_id as a friend
///   (i.e., where friend_steam_id = given_steam_id). In these results, `steam_id` is the friend.
///
/// This is necessary because private accounts may not have their friend list exposed,
/// but we can still find friendships from other public accounts that list this account as a friend.
///
/// # Arguments
/// * `conn` - Database connection
/// * `steam_id` - The SteamID64 to get friendships for
/// * `active_only` -
///   If `true`, returns only active friendships (where unfriend_date is NULL).
///   If `false`, returns both active and inactive friendships.
///
/// To extract the friend's steam_id from the result:
/// - For direct friendships: use `friendship.friend_steam_id`
/// - For reverse friendships: use `friendship.steam_id`
pub fn get_friendships(
    conn: &mut SqliteConnection,
    steam_id: i64,
    active_only: bool,
) -> Result<Vec<Friendship>, diesel::result::Error> {
    use friendship::dsl;

    // Build query for direct friendships: where steam_id = given_steam_id
    let mut direct_query = friendship::table
        .filter(dsl::steam_id.eq(steam_id))
        .into_boxed();

    if active_only {
        direct_query = direct_query.filter(dsl::unfriend_date.is_null());
    }
    let direct_friendships = direct_query.load::<Friendship>(conn)?;

    // Build query for reverse friendships: where friend_steam_id = given_steam_id
    // These represent accounts that have the given steam_id as a friend
    let mut reverse_query = friendship::table
        .filter(dsl::friend_steam_id.eq(steam_id))
        .into_boxed();

    if active_only {
        reverse_query = reverse_query.filter(dsl::unfriend_date.is_null());
    }
    let reverse_friendships = reverse_query.load::<Friendship>(conn)?;

    // Combine both lists
    // Note: We might get duplicates if a friendship exists in both directions,
    // but that's fine since the composite PK ensures uniqueness
    let mut all_friendships = direct_friendships;
    all_friendships.extend(reverse_friendships);

    Ok(all_friendships)
}

pub fn get_friend_ids(
    conn: &mut SqliteConnection,
    steamid: SteamID,
    active_only: bool,
) -> QueryResult<HashSet<SteamID>> {
    let id = steamid.to_u64() as i64;
    Ok(get_friendships(conn, id, active_only)?
        .into_iter()
        .map(|friendship| {
            let friend_id = if friendship.steam_id == id {
                friendship.friend_steam_id
            } else {
                friendship.steam_id
            };
            SteamID::from_u64(friend_id as u64)
        })
        .collect())
}

pub fn get_known_friends(
    conn: &mut SqliteConnection,
    steamid: SteamID,
) -> QueryResult<HashMap<SteamID, KnownFriend>> {
    let id = steamid.to_u64() as i64;
    let mut friends = HashMap::new();
    for row in get_friendships(conn, id, false)? {
        let direct = row.steam_id == id;
        let friend_id = if direct {
            row.friend_steam_id
        } else {
            row.steam_id
        };
        let friend = friends
            .entry(SteamID::from_u64(friend_id as u64))
            .or_insert(KnownFriend {
                name: None,
                removal_observed_at: row.unfriend_date,
            });
        if direct && !row.friend_name.trim().is_empty() && row.friend_name != "Unknown" {
            friend.name = Some(row.friend_name);
        }
        friend.removal_observed_at = friend
            .removal_observed_at
            .zip(row.unfriend_date)
            .map(|(first, second)| first.max(second));
    }
    Ok(friends)
}

pub fn get_account_by_steam_id(
    conn: &mut SqliteConnection,
    steam_id: i64,
) -> Result<Option<Account>, diesel::result::Error> {
    use account::dsl;

    let result = account::table
        .filter(dsl::steam_id.eq(steam_id))
        .first::<Account>(conn)
        .optional()?;

    Ok(result)
}

pub fn get_account_names(conn: &mut SqliteConnection) -> QueryResult<Vec<(i64, String)>> {
    use account::dsl;

    account::table
        .select((dsl::steam_id, dsl::name))
        .order((dsl::name.asc(), dsl::steam_id.asc()))
        .load(conn)
}

pub fn get_manually_added_player_ids(conn: &mut SqliteConnection) -> QueryResult<Vec<u64>> {
    let ids = manually_added_players::table
        .select(manually_added_players::steam_id)
        .order(manually_added_players::steam_id)
        .load::<i64>(conn)?;
    Ok(ids.into_iter().map(|id| id as u64).collect())
}

pub fn add_player_manually(conn: &mut SqliteConnection, steamid: SteamID) -> QueryResult<()> {
    diesel::insert_into(manually_added_players::table)
        .values(manually_added_players::steam_id.eq(steamid.to_u64() as i64))
        .on_conflict(manually_added_players::steam_id)
        .do_nothing()
        .execute(conn)?;
    Ok(())
}

/// Insert or update an account record.
/// Preserve previously fetched profile fields when an update omits them.
pub fn upsert_account(
    conn: &mut SqliteConnection,
    new_account: NewAccount,
) -> QueryResult<Account> {
    use account::dsl;
    use diesel::{dsl::case_when, upsert::excluded};

    diesel::insert_into(account::table)
        .values(&new_account)
        .on_conflict(account::steam_id)
        .do_update()
        .set((
            dsl::name
                .eq(case_when(dsl::name_from_server, dsl::name).otherwise(excluded(dsl::name))),
            dsl::created_date.eq(case_when(
                excluded(dsl::created_date).is_not_null(),
                excluded(dsl::created_date),
            )
            .otherwise(dsl::created_date)),
            dsl::avatar_thumb_url.eq(case_when(
                excluded(dsl::avatar_thumb_url).ne(""),
                excluded(dsl::avatar_thumb_url),
            )
            .otherwise(dsl::avatar_thumb_url)),
            dsl::avatar_full_url.eq(case_when(
                excluded(dsl::avatar_full_url).ne(""),
                excluded(dsl::avatar_full_url),
            )
            .otherwise(dsl::avatar_full_url)),
            dsl::public_profile.eq(&new_account.public_profile),
            dsl::last_updated.eq(&new_account.last_updated),
            // Note: We deliberately do NOT update the *_fetched timestamp fields here
            // to preserve them. They are managed by their respective update functions.
        ))
        .returning(Account::as_returning())
        .get_result(conn)
}

/// Save a name seen in the lobby without marking its Steam profile as fetched.
pub fn upsert_server_name(
    conn: &mut SqliteConnection,
    steam_id: i64,
    name: &str,
) -> QueryResult<usize> {
    use account::dsl;
    use diesel::query_dsl::methods::FilterDsl;

    diesel::insert_into(account::table)
        .values((
            dsl::steam_id.eq(steam_id),
            dsl::name.eq(name),
            dsl::name_from_server.eq(true),
            dsl::avatar_thumb_url.eq(""),
            dsl::avatar_full_url.eq(""),
            dsl::public_profile.eq(false),
            dsl::last_updated.eq(0),
        ))
        .on_conflict(dsl::steam_id)
        .do_update()
        .set((dsl::name.eq(name), dsl::name_from_server.eq(true)))
        .filter(dsl::name.ne(name).or(dsl::name_from_server.eq(false)))
        .execute(conn)
}

/// Insert or update a friendship record.
/// If the friendship already exists, updates the friend_name and keeps friend_date.
/// Reactivates both directions of an observed friendship.
pub fn upsert_friendship(
    conn: &mut SqliteConnection,
    new_friendship: NewFriendship,
) -> Result<(), diesel::result::Error> {
    use friendship::dsl;

    diesel::insert_into(friendship::table)
        .values(&new_friendship)
        .on_conflict((dsl::steam_id, dsl::friend_steam_id))
        .do_update()
        .set((
            dsl::friend_name.eq(diesel::dsl::case_when(
                diesel::upsert::excluded(dsl::friend_name).eq("Unknown"),
                dsl::friend_name,
            )
            .otherwise(diesel::upsert::excluded(dsl::friend_name))),
            dsl::unfriend_date.eq::<Option<i64>>(None),
        ))
        .execute(conn)?;
    diesel::update(
        friendship::table.find((new_friendship.friend_steam_id, new_friendship.steam_id)),
    )
    .set(dsl::unfriend_date.eq::<Option<i64>>(None))
    .filter(dsl::unfriend_date.is_not_null())
    .execute(conn)?;
    Ok(())
}

/// Save when an active friendship was first absent from a complete Steam response.
pub fn record_friendship_removal(
    conn: &mut SqliteConnection,
    steam_id: i64,
    friend_id: i64,
    observed_at: i64,
) -> QueryResult<()> {
    use friendship::dsl;

    let updated = diesel::update(friendship::table)
        .filter(
            dsl::steam_id
                .eq(steam_id)
                .and(dsl::friend_steam_id.eq(friend_id))
                .or(dsl::steam_id
                    .eq(friend_id)
                    .and(dsl::friend_steam_id.eq(steam_id))),
        )
        .filter(dsl::unfriend_date.is_null())
        .set(dsl::unfriend_date.eq(observed_at))
        .execute(conn)?;
    if updated != 0 {
        diesel::insert_into(friendship_removal::table)
            .values((
                friendship_removal::steam_id.eq(steam_id.min(friend_id)),
                friendship_removal::friend_steam_id.eq(steam_id.max(friend_id)),
                friendship_removal::observed_at.eq(observed_at),
            ))
            .on_conflict_do_nothing()
            .execute(conn)?;
    }
    Ok(())
}

/// Insert a new comment record.
/// Does not update if already exists (comments are immutable once created).
pub fn insert_comment(
    conn: &mut SqliteConnection,
    new_comment: NewComment,
) -> Result<(), diesel::result::Error> {
    // Backfill older cached comments by this author when a thumbnail becomes available.
    if !new_comment.writer_avatar_thumb.is_empty() {
        diesel::update(
            comments::table.filter(comments::writer_steam_id.eq(new_comment.writer_steam_id)),
        )
        .set(comments::writer_avatar_thumb.eq(&new_comment.writer_avatar_thumb))
        .execute(conn)?;
    }
    diesel::insert_into(comments::table)
        .values(&new_comment)
        .on_conflict_do_nothing()
        .execute(conn)?;
    Ok(())
}

/// Get all active (non-deleted) comments for a steam_id.
pub fn get_active_comments_for_account(
    conn: &mut SqliteConnection,
    steam_id: i64,
) -> Result<Vec<Comment>, diesel::result::Error> {
    use comments::dsl;

    comments::table
        .filter(dsl::steam_id.eq(steam_id))
        .filter(dsl::deleted_date.is_null())
        .load::<Comment>(conn)
}

/// Insert or update a playtime record.
pub fn upsert_playtime(
    conn: &mut SqliteConnection,
    new_playtime: NewPlaytime,
) -> Result<(), diesel::result::Error> {
    use playtime::dsl;

    diesel::insert_into(playtime::table)
        .values(&new_playtime)
        .on_conflict((dsl::steam_id, dsl::game))
        .do_update()
        .set((
            dsl::play_minutes.eq(&new_playtime.play_minutes),
            dsl::last_updated.eq(&new_playtime.last_updated),
        ))
        .execute(conn)?;
    Ok(())
}

/// Update account's friends_fetched timestamp.
/// If the account doesn't exist, creates a minimal placeholder account record
/// that will be updated by the SteamAPI thread later with full details.
pub fn update_account_friends_fetched(
    conn: &mut SqliteConnection,
    steam_id: i64,
    friends_fetched: i64,
) -> Result<(), diesel::result::Error> {
    use account::dsl;

    // Create a minimal account record with placeholder data if it doesn't exist
    let placeholder_account = NewAccount {
        steam_id,
        name: String::from("Unknown"),
        created_date: None,
        avatar_thumb_url: String::new(),
        avatar_full_url: String::new(),
        public_profile: false,
        last_updated: 0,
        friends_fetched: Some(friends_fetched),
        comments_fetched: None,
        playtimes_fetched: None,
        steam_bans_last_fetched: None,
    };

    // Use INSERT OR REPLACE (UPSERT) to either create or update the record
    // on_conflict will update only friends_fetched if account already exists
    diesel::insert_into(account::table)
        .values(&placeholder_account)
        .on_conflict(account::steam_id)
        .do_update()
        .set(dsl::friends_fetched.eq(Some(friends_fetched)))
        .execute(conn)?;
    Ok(())
}

/// Update account's comments_fetched timestamp.
/// If the account doesn't exist, creates a minimal placeholder account record
/// that will be updated by the SteamAPI thread later with full details.
pub fn update_account_comments_fetched(
    conn: &mut SqliteConnection,
    steam_id: i64,
    comments_fetched: i64,
) -> Result<(), diesel::result::Error> {
    use account::dsl;

    // Create a minimal account record with placeholder data if it doesn't exist
    let placeholder_account = NewAccount {
        steam_id,
        name: String::from("Unknown"),
        created_date: None,
        avatar_thumb_url: String::new(),
        avatar_full_url: String::new(),
        public_profile: false,
        last_updated: 0,
        friends_fetched: None,
        comments_fetched: Some(comments_fetched),
        playtimes_fetched: None,
        steam_bans_last_fetched: None,
    };

    // Use INSERT OR REPLACE (UPSERT) to either create or update the record
    // on_conflict will update only comments_fetched if account already exists
    diesel::insert_into(account::table)
        .values(&placeholder_account)
        .on_conflict(account::steam_id)
        .do_update()
        .set(dsl::comments_fetched.eq(Some(comments_fetched)))
        .execute(conn)?;
    Ok(())
}

/// Update account's playtimes_fetched timestamp.
/// If the account doesn't exist, creates a minimal placeholder account record
/// that will be updated by the SteamAPI thread later with full details.
pub fn update_account_playtimes_fetched(
    conn: &mut SqliteConnection,
    steam_id: i64,
    playtimes_fetched: i64,
) -> Result<(), diesel::result::Error> {
    use account::dsl;

    // Create a minimal account record with placeholder data if it doesn't exist
    let placeholder_account = NewAccount {
        steam_id,
        name: String::from("Unknown"),
        created_date: None,
        avatar_thumb_url: String::new(),
        avatar_full_url: String::new(),
        public_profile: false,
        last_updated: 0,
        friends_fetched: None,
        comments_fetched: None,
        playtimes_fetched: Some(playtimes_fetched),
        steam_bans_last_fetched: None,
    };

    // Use INSERT OR REPLACE (UPSERT) to either create or update the record
    // on_conflict will update only playtimes_fetched if account already exists
    diesel::insert_into(account::table)
        .values(&placeholder_account)
        .on_conflict(account::steam_id)
        .do_update()
        .set(dsl::playtimes_fetched.eq(Some(playtimes_fetched)))
        .execute(conn)?;
    Ok(())
}

/// Get playtime for a specific steam_id and game.
pub fn get_playtime(
    conn: &mut SqliteConnection,
    steam_id: i64,
    game: Game,
) -> Result<Option<super::entities::Playtime>, diesel::result::Error> {
    use playtime::dsl;

    playtime::table
        .filter(dsl::steam_id.eq(steam_id))
        .filter(dsl::game.eq(game))
        .first::<super::entities::Playtime>(conn)
        .optional()
}

//
// Steam Bans queries
//

/// Save or update steam bans for a player
///
/// Uses REPLACE INTO to either insert new ban data or update existing data.
/// This is an upsert operation - it will update if the steam_id already exists,
/// or insert if it doesn't.
pub fn upsert_steam_bans(
    conn: &mut SqliteConnection,
    new_ban: &NewSteamBan,
) -> Result<(), diesel::result::Error> {
    diesel::replace_into(steam_bans::table)
        .values(new_ban)
        .execute(conn)?;
    Ok(())
}

/// Update the steam_bans_last_fetched timestamp for an account
pub fn update_steam_bans_last_fetched(
    conn: &mut SqliteConnection,
    steam_id: i64,
    timestamp: i64,
) -> Result<(), diesel::result::Error> {
    diesel::update(account::table.filter(account::steam_id.eq(steam_id)))
        .set(account::steam_bans_last_fetched.eq(timestamp))
        .execute(conn)?;
    Ok(())
}

// ============================================================================
// Statistics queries
// ============================================================================

/// Get total number of accounts in the database
pub fn get_total_accounts_count(conn: &mut SqliteConnection) -> Result<i64, diesel::result::Error> {
    use diesel::dsl::count_star;

    account::table.select(count_star()).first::<i64>(conn)
}

/// Get count of VAC banned players
pub fn get_vac_banned_count(conn: &mut SqliteConnection) -> Result<i64, diesel::result::Error> {
    use diesel::dsl::count_star;
    use steam_bans::dsl;

    steam_bans::table
        .filter(dsl::vac_banned.eq(true))
        .select(count_star())
        .first::<i64>(conn)
}

/// Get count of community banned players
pub fn get_community_banned_count(
    conn: &mut SqliteConnection,
) -> Result<i64, diesel::result::Error> {
    use diesel::dsl::count_star;
    use steam_bans::dsl;

    steam_bans::table
        .filter(dsl::community_banned.eq(true))
        .select(count_star())
        .first::<i64>(conn)
}
