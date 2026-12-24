use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_location;

use crate::i18n::{Key, t, use_i18n};

#[component]
pub fn MainNav(#[prop(optional)] illustrated: bool) -> impl IntoView {
    let i18n = use_i18n();
    let location = use_location();

    let tabs = [
        ("/", Key::NavGames, "games", "\u{1F3AE}"),
        ("/favorites", Key::NavFavorites, "favourites", "\u{2B50}"),
        ("/search", Key::NavSearch, "search", "\u{1F50D}"),
        ("/settings", Key::NavSettings, "settings", "\u{2699}"),
    ];

    view! {
        <nav class="bottom-nav">
            {tabs.into_iter().map(|(href, label_key, image, icon)| {
                let class = move || {
                    let path = location.pathname.get();
                    let active = if href == "/" {
                        path == "/" || path.starts_with("/games")
                    } else {
                        path.starts_with(href)
                    };
                    if active { "nav-tab active" } else { "nav-tab" }
                };

                let artwork = if illustrated {
                    view! { <img class="nav-icon" src=format!("/static/icons/nav/{image}.svg") alt="" /> }.into_any()
                } else {
                    view! { <span class="nav-icon">{icon}</span> }.into_any()
                };
                view! {
                    <A href=href attr:class=class>
                        {artwork}
                        <span class="nav-label">{move || t(i18n.locale.get(), label_key)}</span>
                    </A>
                }
            }).collect::<Vec<_>>()}
        </nav>
    }
}
