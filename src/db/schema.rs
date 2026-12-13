// @generated automatically by Diesel CLI.

diesel::table! {
    account (steam_id) {
        steam_id -> BigInt,
        name -> Text,
        created_date -> Nullable<BigInt>,
        avatar_thumb_url -> Text,
        avatar_full_url -> Text,
        public_profile -> Bool,
        last_updated -> BigInt,
        friends_fetched -> Nullable<BigInt>,
        comments_fetched -> Nullable<BigInt>,
        playtimes_fetched -> Nullable<BigInt>,
        steam_bans_last_fetched -> Nullable<BigInt>,
        name_from_server -> Bool,
    }
}

diesel::table! {
    comments (id) {
        id -> BigInt,
        steam_id -> BigInt,
        writer_steam_id -> BigInt,
        writer_name -> Text,
        writer_avatar_thumb -> Text,
        comment -> Text,
        created_date -> BigInt,
        deleted_date -> Nullable<BigInt>,
    }
}

diesel::table! {
    friendship (steam_id, friend_steam_id) {
        steam_id -> BigInt,
        friend_steam_id -> BigInt,
        friend_name -> Text,
        friend_date -> BigInt,
        unfriend_date -> Nullable<BigInt>,
    }
}

diesel::table! {
    friendship_removal (steam_id, friend_steam_id, observed_at) {
        steam_id -> BigInt,
        friend_steam_id -> BigInt,
        observed_at -> BigInt,
    }
}

diesel::table! {
    manually_added_players (steam_id) {
        steam_id -> BigInt,
    }
}

diesel::table! {
    player_notes (steam_id) {
        steam_id -> BigInt,
        note -> Text,
        updated_at -> BigInt,
    }
}

diesel::table! {
    player_flags (steam_id, flag_type, source) {
        steam_id -> BigInt,
        flag_type -> Text,
        source -> Text,
        first_seen -> BigInt,
        last_seen -> BigInt,
        notified -> Bool,
    }
}

diesel::table! {
    playtime (steam_id, game) {
        steam_id -> BigInt,
        game -> Text,
        play_minutes -> Nullable<BigInt>,
        last_updated -> BigInt,
    }
}

diesel::table! {
    steam_bans (steam_id) {
        steam_id -> BigInt,
        community_banned -> Bool,
        vac_banned -> Bool,
        number_of_vac_bans -> Integer,
        days_since_last_ban -> Integer,
        number_of_game_bans -> Integer,
        economy_ban -> Text,
    }
}

diesel::joinable!(comments -> account (steam_id));
diesel::joinable!(friendship -> account (steam_id));
diesel::joinable!(player_flags -> account (steam_id));
diesel::joinable!(playtime -> account (steam_id));
// Note: steam_bans is NOT joinable with account - it's intentionally not a foreign key

diesel::allow_tables_to_appear_in_same_query!(
    account,
    comments,
    friendship,
    player_flags,
    player_notes,
    playtime,
    steam_bans,
);
