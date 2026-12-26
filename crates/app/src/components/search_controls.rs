use crate::ui::modern::search::YearFilter;
use crate::{components::search_params::Scope, server_fns};
use leptos::prelude::*;
use replay_control_core::systems::system_display_name;

use crate::components::filter_chips::{ExclusionChips, FilterChips, FilterState};
use crate::i18n::{Key, t, use_i18n};

#[component]
pub fn SearchControls(
    query: RwSignal<String>,
    filters: FilterState,
    #[prop(into)] placeholder: Signal<String>,
    #[prop(into)] show_clones: Signal<bool>,
    #[prop(optional)] modern: bool,
    #[prop(optional)] autofocus: bool,
    #[prop(default = String::new())] filters_class: String,
    #[prop(optional)] genre_dropdown: Option<AnyView>,
    #[prop(optional)] extra_action: Option<AnyView>,
) -> impl IntoView {
    let input_ref = NodeRef::<leptos::html::Input>::new();
    let filter_classes = if filters_class.is_empty() {
        "search-filters".to_string()
    } else {
        format!("search-filters {filters_class}")
    };

    #[cfg(feature = "hydrate")]
    Effect::new(move || {
        if autofocus && let Some(el) = input_ref.get() {
            let _ = el.focus();
        }
    });

    view! {
        <div class="search-page-bar">
            <input
                type="text"
                class="search-page-input"
                node_ref=input_ref
                placeholder=move || placeholder.get()
                prop:value=move || query.get()
                on:input=move |ev| query.set(event_target_value(&ev))
                autofocus=autofocus
            />
        </div>
        <div class=filter_classes>
            {(!modern).then(|| view! { <ExclusionChips filters show_clones /> })}
            <FilterChips filters />
            {genre_dropdown}
            {modern.then(|| view! {
                <YearFilter filters />
                <ExclusionChips filters show_clones />
            })}
            {extra_action.map(|action| view! {
                <div class="search-controls-action">{action}</div>
            })}
        </div>
    }
}

#[component]
pub fn RandomGameButton(
    #[prop(optional)] disabled: Option<Signal<bool>>,
    #[prop(optional)] matched: bool,
    loading: RwSignal<bool>,
    on_click: impl Fn(leptos::ev::MouseEvent) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let i18n = use_i18n();

    view! {
        <button
            class="random-game-btn"
            on:click=on_click
            disabled=move || loading.get()||disabled.is_some_and(|d|d.get())
        >
            <span class="random-game-icon">{"\u{1F3B2}"}</span>
            " "
            {move || if loading.get() {
                t(i18n.locale.get(), Key::CommonLoading)
            } else {
                t(i18n.locale.get(), if matched{Key::SearchRandomMatch}else{Key::SearchRandomGame})
            }}
        </button>
    }
}

#[component]
pub fn FilterToggle(expanded: RwSignal<bool>) -> impl IntoView {
    let i18n = use_i18n();
    view! {                    <button class="collection-filters filter-chip" aria-expanded=move ||expanded.get().to_string()
        on:click=move |_| expanded.update(|value| *value = !*value)>
        {move ||t(i18n.locale.get(), Key::CollectionFilters)}
        {move ||if expanded.get() {" ▴"} else {" ▾"}}
    </button>}
}

#[component]
pub fn SearchScope(
    #[prop(optional)] choices: Option<Signal<Vec<(String, usize)>>>,
    scope: RwSignal<Scope>,
    children: Children,
) -> impl IntoView {
    let i18n = use_i18n();
    let systems = choices
        .is_none()
        .then(|| Resource::new_blocking(|| (), |_| server_fns::get_systems()));
    let open = RwSignal::new(false);
    let toggle = move |_| open.update(|value| *value = !*value);
    let chips = move || {
        let scope_value = scope.get();
        let board = scope_value.board_label();
        let mut chips = Vec::new();
        for id in scope_value.systems {
            let label = system_display_name(&id);
            chips.push(view! {
                <button class="filter-chip filter-chip-active" on:click=move |_| scope.update(|s|s.toggle_system(&id))>{label}" ×"</button>
            }.into_any());
        }
        if !scope_value.developer.is_empty() {
            chips.push(view! {
                <button class="filter-chip filter-chip-active" on:click=move |_| scope.update(|s|s.developer.clear())>{scope_value.developer}" ×"</button>
            }.into_any());
        }
        if !board.is_empty() {
            chips.push(view! {
                <button class="filter-chip filter-chip-active" on:click=move |_| scope.update(|s|s.board.clear())>{board}" ×"</button>
            }.into_any());
        }
        chips
    };
    view! {
        <div class="search-scope">
            <button class="filter-chip choose-systems" aria-expanded=move ||open.get().to_string() on:click=toggle>
                {move || t(i18n.locale.get(),Key::CommonSystems)}{move || if open.get() {" ▴"} else {" ▾"}}
            </button>
            {chips}
            {children()}
        </div>
        <Suspense>
            {move || Suspend::new(async move {
                let items = if let Some(systems)=systems {
                    systems.await?.into_iter().map(|s|(s.folder_name,s.display_name,s.game_count)).collect()
                }else{
                    choices.unwrap().get().into_iter().map(|(id,count)|{
                        let name=system_display_name(&id);
                        (id,name,count)
                    }).collect()
                };
                Ok::<_,ServerFnError>(view! { <SystemPicker items scope open /> })
            })}
        </Suspense>
    }
}

#[component]
fn SystemPicker(
    items: Vec<(String, String, usize)>,
    scope: RwSignal<Scope>,
    open: RwSignal<bool>,
) -> impl IntoView {
    let i18n = use_i18n();
    let find = RwSignal::new(String::new());
    let mut items = items;
    items.retain(|item| item.2 > 0);
    items.sort_by_cached_key(|item| item.1.to_lowercase());
    let items = StoredValue::new(items);
    let options = move || {
        let text = find.read().trim().to_lowercase();
        items.with_value(|list|list.iter().filter(|item| item.1.to_lowercase().contains(&text) || item.0.contains(&text)).map(|item|{
            let id=StoredValue::new(item.0.clone());
            let checked=move || scope.read().systems.contains(&id.get_value());
            let toggle=move |_|scope.update(|s|s.toggle_system(&id.get_value()));
            let name=item.1.clone();
            let count=item.2;
            view! {
                <label><input type="checkbox" prop:checked=checked on:change=toggle />{name}<small>{count}</small></label>
            }
        }).collect_view())
    };
    view! {
        <Show when=move || open.get()>
            <div class="system-picker">
                <input type="search" class="form-input" placeholder=move || t(i18n.locale.get(),Key::SearchSystemsHint) aria-label=move || t(i18n.locale.get(),Key::SearchSystemsHint) bind:value=find />
                <div>{options}</div>
            </div>
        </Show>
    }
}
