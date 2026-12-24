use crate::i18n::{Key, t, use_i18n};
use leptos::prelude::*;

#[component]
pub fn VisibilityToggle(visible: RwSignal<bool>) -> impl IntoView {
    let i18n = use_i18n();
    let label = move || {
        t(
            i18n.locale.get(),
            if visible.get() {
                Key::HideValue
            } else {
                Key::ShowValue
            },
        )
    };
    view! {
        <button type="button" class="toggle-password" aria-label=label title=label
            on:click=move |_| visible.update(|value| *value = !*value)>
            <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor"
                stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M2 12Q12 -3 22 12Q12 27 2 12Z"/>
                <circle cx="12" cy="12" r="3"/>
                <Show when=move || visible.get()><path d="M3 3L21 21"/></Show>
            </svg>
        </button>
    }
}
