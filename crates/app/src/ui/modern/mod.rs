pub mod collection;
pub mod home;
pub mod search;
pub mod settings;
use leptos::prelude::*;
use leptos_router::components::A;

use crate::components::nav::MainNav;
use crate::i18n::{Key, t, use_i18n};

#[component]
pub fn Layout(children: Children) -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <div class="app modern">
            <header class="modern-header">
                <A href="/" attr:class="app-title-link">
                    <img class="top-bar-icon" src="/static/branding/app-icon.png" alt="" />
                    <span class="app-logo" aria-label="Replay Control"></span>
                </A>
                <MainNav illustrated=true />
                <A href="/settings#settings-insiders" attr:class="modern-insiders">
                    <span aria-hidden="true">"✦"</span>
                    {move || t(i18n.locale.get(), Key::RcInsiders)}
                </A>
            </header>
            {children()}
        </div>
    }
}

#[component]
pub fn HomeShortcuts() -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <nav class="modern-shortcuts">
            <a href="#home-library">{move || t(i18n.locale.get(), Key::CommonSystems)}" ↓"</a>
            <a href="#home-discover">{move || t(i18n.locale.get(), Key::HomeDiscover)}" ↓"</a>
        </nav>
    }
}
