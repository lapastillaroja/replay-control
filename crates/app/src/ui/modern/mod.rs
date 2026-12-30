pub mod collection;
pub mod favorite_backup;
pub mod home;
pub mod playlists;
pub mod search;
pub mod settings;
use leptos::prelude::*;
use leptos_router::components::A;

use crate::components::nav::MainNav;

#[component]
pub fn Layout(children: Children) -> impl IntoView {
    view! {
        <div class="app modern">
            <header class="modern-header">
                <A href="/" attr:class="app-title-link">
                    <img class="top-bar-icon" src="/static/branding/rc-arcade-knight-transparent.png" alt="" />
                    <span class="app-logo" aria-label="Replay Control"></span>
                </A>
                <MainNav illustrated=true />
            </header>
            {children()}
        </div>
    }
}
