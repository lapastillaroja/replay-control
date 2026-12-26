use leptos::prelude::*;

use leptos_router::params::ParamsMap;
use replay_control_core::{collection::Collection, search_scoring::SearchText};

use replay_control_core::{arcade_board::ArcadeBoard, systems::system_display_name};
use serde::{Deserialize, Serialize};

use crate::components::filter_chips::FilterState;
use crate::i18n::{Key, Locale, t, tf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scope {
    pub systems: Vec<String>,
    pub developer: String,
    pub board: String,
}

impl Scope {
    pub fn from_query(map: &ParamsMap) -> Self {
        let mut systems: Vec<_> = map
            .get("system")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        systems.sort();
        systems.dedup();
        Self {
            systems,
            developer: map.get("developer").unwrap_or_default(),
            board: map.get("board").unwrap_or_default(),
        }
    }
    pub fn collection(&self) -> Option<Collection> {
        Collection::single(&self.systems, &self.developer, &self.board)
    }
    pub fn active(&self) -> bool {
        !self.systems.is_empty() || !self.developer.is_empty() || !self.board.is_empty()
    }
    pub fn board_label(&self) -> String {
        ArcadeBoard::from_tag(&self.board)
            .map(|board| board.display_label())
            .unwrap_or_else(|| self.board.clone())
    }
    pub fn add_collection(&mut self, topic: &Collection) {
        match topic {
            Collection::System(id) => {
                if let Err(index) = self.systems.binary_search(id) {
                    self.systems.insert(index, id.clone());
                }
            }
            Collection::Developer(name) => self.developer.clone_from(name),
            Collection::Board(board) => self.board = board.as_tag().into(),
        }
    }

    pub fn toggle_system(&mut self, id: &str) {
        match self.systems.binary_search_by(|v| v.as_str().cmp(id)) {
            Ok(index) => {
                self.systems.remove(index);
            }
            Err(index) => self.systems.insert(index, id.to_owned()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchParams {
    pub scope: Scope,
    pub query: String,
    pub only_mature: bool,
    pub hide_hacks: bool,
    pub hide_translations: bool,
    pub hide_betas: bool,
    pub hide_clones: bool,
    pub multiplayer_only: bool,
    pub coop_only: bool,
    pub has_achievements: bool,
    pub genre: String,
    pub min_rating: Option<f32>,
    pub min_year: Option<u16>,
    pub max_year: Option<u16>,
}

impl SearchParams {
    pub fn read(query: String, filters: FilterState, scope: Scope) -> Self {
        Self {
            query,
            scope,
            only_mature: filters.only_mature.get(),
            hide_hacks: filters.hide_hacks.get(),
            hide_translations: filters.hide_translations.get(),
            hide_betas: filters.hide_betas.get(),
            hide_clones: filters.hide_clones.get(),
            multiplayer_only: filters.multiplayer_only.get(),
            coop_only: filters.coop_only.get(),
            has_achievements: filters.has_achievements.get(),
            genre: filters.genre.get(),
            min_rating: filters.min_rating.get(),
            min_year: filters.min_year.get(),
            max_year: filters.max_year.get(),
        }
    }

    pub fn apply(
        self,
        filters: FilterState,
        scope: RwSignal<Scope>,
        query: RwSignal<String>,
        debounced: RwSignal<String>,
    ) {
        scope.set(self.scope);
        query.set(self.query.clone());
        debounced.set(self.query);
        filters.only_mature.set(self.only_mature);
        filters.hide_hacks.set(self.hide_hacks);
        filters.hide_translations.set(self.hide_translations);
        filters.hide_betas.set(self.hide_betas);
        filters.hide_clones.set(self.hide_clones);
        filters.multiplayer_only.set(self.multiplayer_only);
        filters.coop_only.set(self.coop_only);
        filters.has_achievements.set(self.has_achievements);
        filters.genre.set(self.genre);
        filters.min_rating.set(self.min_rating);
        filters.min_year.set(self.min_year);
        filters.max_year.set(self.max_year);
    }

    pub fn searchable(&self) -> bool {
        SearchText::classify(&self.query) != SearchText::TooShort && self.has_criteria()
    }

    pub fn has_criteria(&self) -> bool {
        self.scope.active()
            || !self.query.trim().is_empty()
            || !self.genre.is_empty()
            || self.multiplayer_only
            || self.coop_only
            || self.has_achievements
            || self.min_rating.is_some()
            || self.min_year.is_some()
            || self.max_year.is_some()
    }

    fn exclusions(&self) -> [(bool, &'static str, Key); 4] {
        [
            (self.hide_hacks, "hide_hacks", Key::FilterHideHacks),
            (
                self.hide_translations,
                "hide_translations",
                Key::FilterHideTranslations,
            ),
            (self.hide_betas, "hide_betas", Key::FilterHideBetas),
            (self.hide_clones, "hide_clones", Key::FilterHideClones),
        ]
    }

    pub fn query_string(&self) -> String {
        let mut params = Vec::new();
        for (key, value) in [
            ("q", &self.query),
            ("genre", &self.genre),
            ("system", &self.scope.systems.join(",")),
            ("developer", &self.scope.developer),
            ("board", &self.scope.board),
        ] {
            if !value.is_empty() {
                params.push(format!("{key}={}", urlencoding::encode(value)));
            }
        }
        let flags = [
            (self.only_mature, "only_mature"),
            (self.multiplayer_only, "multiplayer"),
            (self.coop_only, "coop"),
            (self.has_achievements, "has_achievements"),
        ];
        for (enabled, key) in flags
            .into_iter()
            .chain(self.exclusions().map(|(value, key, _)| (value, key)))
        {
            if enabled {
                params.push(format!("{key}=true"));
            }
        }
        if let Some(rating) = self.min_rating {
            params.push(format!("min_rating={rating}"));
        }
        if let Some(year) = self.min_year {
            params.push(format!("min_year={year}"));
        }
        if let Some(year) = self.max_year {
            params.push(format!("max_year={year}"));
        }
        if params.is_empty() {
            String::new()
        } else {
            format!("?{}", params.join("&"))
        }
    }

    pub fn href(&self) -> String {
        format!("/search{}", self.query_string())
    }

    pub fn exact_href(&self) -> String {
        let href = self.href();
        #[cfg(feature = "hydrate")]
        {
            use crate::ui::modern::search::hide_variants;
            if self.searchable()
                && !self.exclusions().iter().any(|(hidden, _, _)| *hidden)
                && hide_variants()
            {
                return format!("{href}&variants=all");
            }
        }
        href
    }

    pub fn suggestion(&self, locale: Locale) -> String {
        let mut parts = Vec::new();
        for text in [self.query.trim(), self.genre.trim()] {
            if !text.is_empty() {
                parts.push(text.to_owned());
            }
        }
        if !self.scope.developer.is_empty() {
            parts.push(self.scope.developer.clone());
        }
        if !self.scope.board.is_empty() {
            parts.push(self.scope.board_label());
        }
        if let Some(first) = self.scope.systems.first() {
            let mut system = system_display_name(first);
            if self.scope.systems.len() > 1 {
                system.push_str(&format!(" +{}", self.scope.systems.len() - 1));
            }
            parts.push(system);
        }
        if let Some(period) = year_label(locale, self.min_year, self.max_year) {
            parts.push(period);
        }
        if let Some(rating) = self.min_rating {
            parts.push(format!("★ {rating}+"));
        }
        let icon = if self.coop_only {
            parts.push(t(locale, Key::SearchDuo).into());
            "🤝"
        } else if self.multiplayer_only {
            parts.push(t(locale, Key::SearchParty).into());
            "🕹️"
        } else if self.has_achievements {
            "🏆"
        } else if self.min_year.is_some() || self.max_year.is_some() {
            "📼"
        } else {
            "🎮"
        };
        if self.has_achievements {
            parts.push(t(locale, Key::SearchHunt).into());
        }
        if self.only_mature {
            parts.push(t(locale, Key::GameDetailMatureCategory).into());
        }
        if self.hide_hacks && self.hide_translations && self.hide_betas && self.hide_clones {
            parts.push(t(locale, Key::SearchOriginals).into());
        } else {
            for (enabled, _, key) in self.exclusions() {
                if enabled {
                    parts.push(t(locale, key).into());
                }
            }
        }
        let name = format!("{icon} {}", parts.join(" · "));
        if name.chars().count() > 80 {
            name.chars().take(79).chain(['…']).collect()
        } else {
            name
        }
    }
}

pub fn year_label(locale: Locale, start: Option<u16>, end: Option<u16>) -> Option<String> {
    Some(match (start, end) {
        (Some(a), Some(b)) if a.is_multiple_of(10) && b.checked_sub(a) == Some(9) => {
            tf(locale, Key::YearDecade, &[&a.to_string()])
        }
        (Some(a), Some(b)) if a == b => a.to_string(),
        (Some(a), Some(b)) => format!("{a}–{b}"),
        (Some(a), None) => format!("{a}+"),
        (None, Some(b)) => format!("≤ {b}"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn related_filters_refine_the_current_search() {
        let mut params = SearchParams {
            query: "street".into(),
            min_year: Some(1990),
            ..Default::default()
        };
        let system = Collection::System("arcade_fbneo".into());
        params.scope.add_collection(&system);
        params
            .scope
            .add_collection(&Collection::Developer("Capcom".into()));
        params
            .scope
            .add_collection(&Collection::Board(ArcadeBoard::Cps2));
        params.scope.add_collection(&system);
        assert_eq!(
            params.href(),
            "/search?q=street&system=arcade_fbneo&developer=Capcom&board=cps2&min_year=1990"
        );
        assert!(params.scope.collection().is_none());
    }

    #[test]
    fn encoded_link_and_readable_name_share_filters() {
        let params = SearchParams {
            query: "A & B".into(),
            genre: "Beat 'em up".into(),
            min_year: Some(1990),
            max_year: Some(1999),
            min_rating: Some(4.5),
            coop_only: true,
            ..Default::default()
        };
        assert_eq!(
            params.href(),
            "/search?q=A%20%26%20B&genre=Beat%20%27em%20up&coop=true&min_rating=4.5&min_year=1990&max_year=1999"
        );
        assert_eq!(
            params.suggestion(Locale::Es),
            "🤝 A & B · Beat 'em up · Años 1990 · ★ 4.5+ · Cooperativo de sofá"
        );
    }

    #[test]
    fn achievements_can_stand_alone_but_exclusions_cannot() {
        let mut params = SearchParams {
            hide_hacks: true,
            ..Default::default()
        };
        assert!(!params.searchable());
        params.has_achievements = true;
        assert!(params.searchable());
        assert_eq!(
            params.href(),
            "/search?has_achievements=true&hide_hacks=true"
        );
    }
}
