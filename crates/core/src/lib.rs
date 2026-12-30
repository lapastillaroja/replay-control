pub mod asset_health;
pub mod auth;
pub mod collection;
pub mod error;
pub mod insiders;
pub mod languages;
pub mod locale;
pub mod replay_api;
pub mod replay_settings;
pub mod runtime_env;
pub mod search_scoring;
pub mod storage_id;
pub mod update;

mod platform;
pub use platform::arcade_board;
pub use platform::systems;

mod game;
pub use game::date_precision;
pub use game::date_precision::DatePrecision;
pub use game::developer;
pub use game::game_ref;
pub use game::genre;
pub use game::rom_tags;
pub use game::title_utils;

pub mod library;
pub use library::db as library_db;
pub use library::favorites;
pub use library::manuals::game_docs;
pub use library::manuals::retrokit as retrokit_manuals;
pub use library::recents;
pub use library::resource_kind;
pub use library::roms;

pub mod user_data;
pub use user_data as user_data_db;

pub mod settings;
pub use settings::skins;

mod capture;
pub use capture::video_url;

pub mod community;
pub mod playlist;
