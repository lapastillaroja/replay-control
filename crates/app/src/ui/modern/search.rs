use crate::components::filter_chips::FilterState;
use crate::components::saved_searches::year_label;
use crate::i18n::{Key, t, use_i18n};
use leptos::prelude::*;
#[cfg(feature = "hydrate")]
use leptos_router::params::ParamsMap;

#[cfg(feature = "hydrate")]
const KEY: &str = "replay_hide_variants";

#[cfg(feature = "hydrate")]
pub fn hide_variants() -> bool {
    window()
        .local_storage()
        .ok()
        .flatten()
        .and_then(|store| store.get_item(KEY).ok().flatten())
        .as_deref()
        == Some("true")
}

#[cfg(feature = "hydrate")]
pub fn apply_defaults(params: &ParamsMap, filters: FilterState) {
    if params
        .latest_values()
        .all(|(key, _)| matches!(key.as_ref(), "system" | "developer" | "board" | "q"))
    {
        Effect::new(move |_| {
            if hide_variants() {
                filters.hide_hacks.set(true);
                filters.hide_betas.set(true);
                filters.hide_translations.set(true);
                filters.hide_clones.set(true);
            }
        });
    }
}

#[component]
pub fn SearchPreference() -> impl IntoView {
    let i18n = use_i18n();
    let enabled = RwSignal::new(false);
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| enabled.set(hide_variants()));
    let toggle = move |event| {
        let checked = event_target_checked(&event);
        #[cfg(feature = "hydrate")]
        if let Ok(Some(store)) = window().local_storage() {
            let _ = if checked {
                store.set_item(KEY, "true")
            } else {
                store.remove_item(KEY)
            };
        }
        enabled.set(checked);
    };
    view! {
        <label class="search-preference">
            <input type="checkbox" prop:checked=move || enabled.get() on:change=toggle />
            {move || t(i18n.locale.get(), Key::SearchExclusions)}
        </label>
    }
}

fn parse_year(value: &str) -> Option<Option<u16>> {
    if value.is_empty() {
        return Some(None);
    }
    value
        .parse::<u16>()
        .ok()
        .filter(|year| (1900..=2099).contains(year))
        .map(Some)
}

#[component]
pub fn YearFilter(filters: FilterState) -> impl IntoView {
    let i18n = use_i18n();
    let open = RwSignal::new(false);
    let start = RwSignal::new(String::new());
    let end = RwSignal::new(String::new());
    let range = move || {
        let from = parse_year(&start.read())?;
        let to = parse_year(&end.read())?;
        if from.zip(to).is_some_and(|(a, b)| a > b) {
            return None;
        }
        Some((from, to))
    };
    let label = move || {
        year_label(
            i18n.locale.get(),
            filters.min_year.get(),
            filters.max_year.get(),
        )
    };
    let title = move || label().unwrap_or_else(|| t(i18n.locale.get(), Key::FilterYears).into());
    let toggle = move |_| {
        start.set(
            filters
                .min_year
                .get_untracked()
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        end.set(
            filters
                .max_year
                .get_untracked()
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        open.update(|value| *value = !*value);
    };
    let set = move |from, to| {
        filters.min_year.set(from);
        filters.max_year.set(to);
        open.set(false);
    };
    let apply = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if let Some((from, to)) = range() {
            set(from, to);
        }
    };
    let decades = move || {
        (1970..=2020)
            .step_by(10)
            .map(|year| {
                let from = Some(year);
                let to = Some(year + 9);
                let selected =
                    move || filters.min_year.get() == from && filters.max_year.get() == to;
                view! {
                    <button type="button" class="filter-chip" on:click=move |_| set(from,to)
                        aria-pressed=move || selected().to_string()>
                        {move || year_label(i18n.locale.get(), from, to)}
                    </button>
                }
            })
            .collect_view()
    };
    view! {
        <button class="filter-chip year-filter" class:filter-chip-active=move || label().is_some() || open.get()
            aria-expanded=move || open.get().to_string() on:click=toggle>
            {title}{move || if open.get() {" ▴"} else {" ▾"}}
        </button>
        <Show when=move || open.get()>
            <form class="year-editor" on:submit=apply>
                {decades}
                <label>{move ||t(i18n.locale.get(),Key::YearStart)}
                    <input type="number" inputmode="numeric" min="1900" max="2099" bind:value=start />
                </label>
                <label>{move ||t(i18n.locale.get(),Key::YearEnd)}
                    <input type="number" inputmode="numeric" min="1900" max="2099" bind:value=end />
                </label>
                <button class="filter-chip" type="submit" disabled=move || range().is_none()>{move ||t(i18n.locale.get(),Key::GameSettingsApply)}</button>
                <button class="filter-chip" type="button" on:click=move |_|set(None,None)>{move ||t(i18n.locale.get(),Key::PlayerControlReset)}</button>
            </form>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_year_or_unbounded() {
        assert_eq!(parse_year(""), Some(None));
        assert_eq!(parse_year("1987"), Some(Some(1987)));
        assert_eq!(parse_year("98"), None);
        assert_eq!(parse_year("20200"), None);
    }
}
