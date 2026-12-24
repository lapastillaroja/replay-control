use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::params::ParamsMap;
use replay_control_core::collection::Collection;
use replay_control_core::insiders::Access;
use replay_control_core::{arcade_board::ArcadeBoard, systems::system_display_name};
use serde::{Deserialize, Serialize};

use crate::components::filter_chips::FilterState;
use crate::i18n::{Key, Locale, t, tf, use_i18n};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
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

    fn suggestion(&self, locale: Locale) -> String {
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

#[derive(Clone, Serialize, Deserialize)]
struct SavedSearch {
    name: String,
    params: SearchParams,
}

#[derive(Clone, Copy)]
struct SavedSearches {
    access: RwSignal<Access>,
    items: RwSignal<Vec<SavedSearch>>,
    error: RwSignal<bool>,
}

#[cfg(feature = "hydrate")]
const STORAGE_KEY: &str = "replay_saved_searches";

#[cfg(feature = "hydrate")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

#[cfg(feature = "hydrate")]
fn load(storage: &web_sys::Storage) -> Option<Vec<SavedSearch>> {
    match storage.get_item(STORAGE_KEY).ok()? {
        None => Some(Vec::new()),
        Some(json) => serde_json::from_str(&json).ok(),
    }
}

pub(crate) fn provide_saved_searches() {
    let saved = SavedSearches {
        access: expect_context(),
        items: RwSignal::new(Vec::new()),
        error: RwSignal::new(false),
    };
    provide_context(saved);
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        if saved.access.get().preview_enabled() {
            saved
                .items
                .set(storage().as_ref().and_then(load).unwrap_or_default());
        } else {
            saved.items.set(Vec::new());
        }
    });
}

impl SavedSearches {
    fn visible(self) -> bool {
        self.access.get().preview_enabled() && !self.items.read().is_empty()
    }

    fn change(self, edit: impl FnOnce(&mut Vec<SavedSearch>)) -> bool {
        if !self.access.get_untracked().preview_enabled() {
            return false;
        }
        #[cfg(feature = "hydrate")]
        let Some(mut items) = storage().as_ref().and_then(load) else {
            self.error.set(true);
            return false;
        };
        #[cfg(not(feature = "hydrate"))]
        let mut items = self.items.get_untracked();
        edit(&mut items);
        #[cfg(feature = "hydrate")]
        {
            let success = storage()
                .and_then(|s| {
                    if items.is_empty() {
                        s.remove_item(STORAGE_KEY).ok()
                    } else {
                        s.set_item(STORAGE_KEY, &serde_json::to_string(&items).ok()?)
                            .ok()
                    }
                })
                .is_some();
            self.error.set(!success);
            if !success {
                return false;
            }
        }
        self.items.set(items);
        true
    }
}

#[component]
pub(crate) fn SavedLinks(#[prop(optional)] load: Option<Callback<SearchParams>>) -> impl IntoView {
    let saved = expect_context::<SavedSearches>();
    let i18n = use_i18n();
    let links = move || {
        saved
            .items
            .read()
            .iter()
            .rev()
            .take(if load.is_some() { 5 } else { usize::MAX })
            .map(|entry| {
                let href = entry.params.exact_href();
                let name = entry.name.clone();
                let params = entry.params.clone();
                let open = move |event: leptos::ev::MouseEvent| {
                    if let Some(load) = load
                        && !event.ctrl_key()
                        && !event.meta_key()
                        && !event.shift_key()
                        && !event.alt_key()
                    {
                        event.prevent_default();
                        load.run(params.clone());
                    }
                };
                view! { <a href=href class="discover-link" on:click=open>{name}</a> }
            })
            .collect_view()
    };
    view! {
        <Show when=move || saved.visible()>
            <section class="section saved-searches">
                <div class="section-header">
                    <h2 class="section-title">{move || t(i18n.locale.get(),Key::SavedSearches)}</h2>
                    {load.map(move |_| view! {
                        <A href="/settings/searches" attr:class="section-link">{move || t(i18n.locale.get(),Key::ManageSearches)}</A>
                    })}
                </div>
                <div class="discover-links">{links}</div>
            </section>
        </Show>
    }
}

#[component]
pub(crate) fn SaveSearch(
    current: Memo<SearchParams>,
    editing: bool,
    load: Callback<SearchParams>,
) -> impl IntoView {
    let saved = expect_context::<SavedSearches>();
    let i18n = use_i18n();
    let original = RwSignal::new(None::<SearchParams>);
    let name = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    let existing = move || {
        saved.items.read().iter().any(|entry| {
            entry.params == *current.read() && Some(&entry.params) != original.read().as_ref()
        })
    };
    let start = move || {
        let params = current.get_untracked();
        let found = saved
            .items
            .read_untracked()
            .iter()
            .find(|item| item.params == params)
            .map(|item| item.name.clone());
        original.set(found.as_ref().map(|_| params.clone()));
        name.set(found.unwrap_or_else(|| params.suggestion(i18n.locale.get_untracked())));
        open.set(true);
    };
    if editing {
        let initial = current.get_untracked();
        let mut initialized = false;
        Effect::new(move |_| {
            if !initialized
                && let Some(entry) = saved
                    .items
                    .read()
                    .iter()
                    .find(|entry| entry.params == initial)
            {
                initialized = true;
                original.set(Some(initial.clone()));
                name.set(entry.name.clone());
                open.set(true);
            }
        });
    }
    let save = move |_| {
        let params = current.get_untracked();
        let name = name.read_untracked().trim().to_owned();
        if name.is_empty() || !params.searchable() || untrack(existing) {
            return;
        }
        let entry = SavedSearch { name, params };
        if saved.change(|items| {
            if let Some(item) = items.iter_mut().find(|item| {
                item.params == entry.params
                    || Some(&item.params) == original.read_untracked().as_ref()
            }) {
                *item = entry;
            } else {
                items.push(entry);
            }
        }) {
            open.set(false);
            original.set(None);
        }
    };
    let reset = move |_| {
        open.set(false);
        original.set(None);
        load.run(SearchParams::default());
    };
    let cancel = move |_| {
        open.set(false);
        original.set(None);
    };
    let label = move || {
        if existing() {
            Key::SearchSaved
        } else {
            Key::SaveSearch
        }
    };
    view! {
        <Show when=move || open.get() || *current.read()!=SearchParams::default()>
            <div class="search-tools">
                <button class="search-reset" on:click=reset>{move || t(i18n.locale.get(),Key::SearchClear)}</button>
                <Show when=move || saved.access.get().preview_enabled() && (open.get() || current.read().searchable())>
                    <Show when=move || open.get() fallback=move || view! {
                        <button class="save-search" on:click=move |_| start()>{move || t(i18n.locale.get(),label())}</button>
                    }>
                        <input class="form-input search-name" maxlength="80" bind:value=name aria-label=move || t(i18n.locale.get(), Key::SearchName) />
                        <button class="save-search" disabled=move || name.read().trim().is_empty() || existing() || !current.read().searchable() on:click=save>{move || t(i18n.locale.get(),Key::CommonSave)}</button>
                        <button on:click=cancel>{move || t(i18n.locale.get(),Key::CommonCancel)}</button>
                        <span class="form-hint">{move || t(i18n.locale.get(),if existing() {Key::SearchConflict} else {Key::SearchLocalHint})}</span>
                    </Show>
                    <Show when=move || saved.error.get()><span role="alert">{move || t(i18n.locale.get(),Key::SearchStorageError)}</span></Show>
                </Show>
            </div>
        </Show>
    }
}

#[component]
pub(crate) fn SavedSearchSettings() -> impl IntoView {
    let saved = expect_context::<SavedSearches>();
    let i18n = use_i18n();
    view! {
        <Show when=move || saved.access.get().preview_enabled()>
            <div class="menu-list">
                <A href="/settings/searches" attr:class="menu-item">
                    <span class="menu-label">{move || t(i18n.locale.get(),Key::SavedSearches)}</span>
                    <span>{move || saved.items.read().len()}</span>
                    <span class="menu-chevron">"›"</span>
                </A>
            </div>
        </Show>
    }
}

#[component]
pub(crate) fn SavedSearchPage() -> impl IntoView {
    let saved = expect_context::<SavedSearches>();
    let i18n = use_i18n();
    let deleting = RwSignal::new(None::<SearchParams>);
    let rows = move || {
        saved
            .items
            .get()
            .into_iter()
            .rev()
            .map(|item| saved_row(item, saved, deleting))
            .collect_view()
    };
    view! {
        <div class="page settings-page">
            <div class="rom-header">
                <A href="/settings#settings-library-games" attr:class="back-btn">{move || t(i18n.locale.get(),Key::GamesBack)}</A>
                <h2 class="page-title">{move || t(i18n.locale.get(),Key::SavedSearches)}</h2>
            </div>
            <Show when=move || saved.access.get().preview_enabled() fallback=move || view! {
                <A href="/search" attr:class="section-link">{move || t(i18n.locale.get(),Key::NavSearch)}</A>
            }>
            <section class="saved-search-settings">
                <p class="form-hint">{move || t(i18n.locale.get(),Key::SearchLocalHint)}</p>
                <Show when=move || saved.items.read().is_empty()>
                    <A href="/search" attr:class="section-link">{move ||t(i18n.locale.get(),Key::SearchEmptySaved)}</A>
                </Show>
                {rows}
                <Show when=move || saved.error.get()><span role="alert">{move || t(i18n.locale.get(),Key::SearchStorageError)}</span></Show>
            </section>
            </Show>
        </div>
    }
}

fn saved_row(
    item: SavedSearch,
    saved: SavedSearches,
    deleting: RwSignal<Option<SearchParams>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let href = item.params.exact_href();
    let edit = format!("{href}&edit=true");
    let params = StoredValue::new(item.params);
    let confirm = move || deleting.read().as_ref() == Some(&params.get_value());
    let remove = move |_| {
        if untrack(confirm) {
            saved.change(|items| items.retain(|entry| entry.params != params.get_value()));
            deleting.set(None);
        } else {
            deleting.set(Some(params.get_value()));
        }
    };
    view! {
        <div class="saved-row">
            <A href=href>{item.name}</A>
            <A href=edit>{move || t(i18n.locale.get(),Key::SearchEdit)}</A>
            <Show when=confirm>
                <span>{move || t(i18n.locale.get(),Key::SearchDelete)}</span>
                <button on:click=move |_| deleting.set(None)>{move || t(i18n.locale.get(),Key::CommonCancel)}</button>
            </Show>
            <button class="delete-search" on:click=remove>{move || t(i18n.locale.get(), Key::CommonDelete)}</button>
        </div>
    }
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
