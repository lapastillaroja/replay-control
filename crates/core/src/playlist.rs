use serde::{Deserialize, Serialize};

pub const FREE_LIMIT: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GameKey {
    pub system: String,
    pub filename: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Artwork {
    #[default]
    Automatic,
    Cover(GameKey),
    Featured(Option<GameKey>),
    Panorama(Option<GameKey>),
    Systems,
    Icon(String),
    Upload,
}

impl Artwork {
    pub fn pin(&self) -> Option<&GameKey> {
        match self {
            Self::Cover(game) | Self::Featured(Some(game)) | Self::Panorama(Some(game)) => {
                Some(game)
            }
            _ => None,
        }
    }

    pub fn with_pin(&self, game: Option<GameKey>) -> Self {
        match self {
            Self::Featured(_) => Self::Featured(game),
            Self::Panorama(_) => Self::Panorama(game),
            _ => game.map(Self::Cover).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub search: Option<String>,
    pub visible: bool,
    pub artwork: Artwork,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Edit {
    Create {
        name: String,
        search: Option<String>,
        game: Option<GameKey>,
    },
    Rename(String),
    Search {
        name: String,
        query: String,
    },
    Visible(bool),
    Artwork(Artwork),
    Move(usize),
    Add(GameKey),
    Remove(GameKey),
    MoveGame(GameKey, usize),
    Delete,
    Duplicate,
    NewestFirst,
}
