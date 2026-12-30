use crate::arcade_board::ArcadeBoard;
use crate::systems::{find_system, system_display_name};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Collection {
    System(String),
    Developer(String),
    Board(ArcadeBoard),
}

impl Collection {
    pub fn single(systems: &[String], developer: &str, board: &str) -> Option<Self> {
        match (systems, developer, board) {
            ([system], "", "") => Some(Self::System(system.clone())),
            ([], "", tag) => ArcadeBoard::from_tag(tag).map(Self::Board),
            ([], name, "") => Some(Self::Developer(name.to_owned())),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::System(system) => system_display_name(system),
            Self::Developer(name) => name.clone(),
            Self::Board(board) => board.display_name().to_owned(),
        }
    }

    pub fn manufacturer(&self) -> Option<&'static str> {
        match self {
            Self::System(system) => find_system(system).map(|sys| sys.manufacturer),
            Self::Developer(_) => None,
            Self::Board(board) => Some(board.manufacturer()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_requires_one_dimension_and_one_value() {
        let systems = ["sega_smd".into(), "sega_sms".into()];
        assert_eq!(Collection::single(&[], "", ""), None);
        assert_eq!(Collection::single(&systems, "", ""), None);
        assert_eq!(Collection::single(&systems[..1], "Sega", ""), None);
        assert_eq!(Collection::single(&[], "Capcom", "cps2"), None);
        assert_eq!(
            Collection::single(&[], "", "cps2"),
            Some(Collection::Board(ArcadeBoard::Cps2))
        );
        assert_eq!(
            Collection::single(&[], "Capcom", ""),
            Some(Collection::Developer("Capcom".into()))
        );
        assert_eq!(
            Collection::single(&systems[..1], "", ""),
            Some(Collection::System("sega_smd".into()))
        );
    }
}
