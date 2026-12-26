use leptos::prelude::*;
use leptos_router::components::A;

use crate::components::{
    boxart_placeholder::BoxArtPlaceholder, now_playing_bar::SaveStateRevision,
};
use crate::server_fns::GameRef;
use crate::ui::modern::home::FeaturedActions;
use replay_control_core::{insiders::Interface, replay_api::ReplayApiStatus};

#[derive(Clone, Copy)]
pub struct FeaturedControls(Option<(RwSignal<ReplayApiStatus>, SaveStateRevision)>);

impl FeaturedControls {
    pub fn from_context() -> Self {
        Self(
            (expect_context::<Interface>() == Interface::Modern)
                .then(|| (expect_context(), expect_context())),
        )
    }
}

#[component]
pub fn FeaturedGame(
    game: GameRef,
    box_art_url: Option<String>,
    controls: FeaturedControls,
) -> impl IntoView {
    let href = format!(
        "/games/{}/{}",
        game.system,
        urlencoding::encode(&game.rom_filename)
    );
    let name = game
        .display_name
        .clone()
        .unwrap_or_else(|| game.rom_filename.clone());
    let system = game.system_display.clone();
    let system_folder = game.system.clone();
    let has_art = box_art_url.is_some();
    let placeholder_name = name.clone();
    let placeholder_folder = system_folder;

    let link = view! {
        <A href=href attr:class="hero-card rom-name-link">
            {if has_art {
                view! { <img class="hero-thumb" src=box_art_url loading="lazy" /> }.into_any()
            } else {
                view! {
                    <div class="hero-thumb-placeholder">
                        <BoxArtPlaceholder system=placeholder_folder name=placeholder_name size="hero".to_string() />
                    </div>
                }.into_any()
            }}
            <div class="hero-info">
                <h3 class="hero-title">{name}</h3>
                <p class="hero-system">{system}</p>
            </div>
        </A>
    };
    match controls.0 {
        Some((api, revision)) => {
            view! { <div class="featured-game">{link}<FeaturedActions game api revision /></div> }
                .into_any()
        }
        None => link.into_any(),
    }
}

/// Reusable card for horizontal game scroll strips.
/// Used on the home page (recently played) and favorites page (recently added).
#[component]
pub fn GameScrollCard(
    href: String,
    name: String,
    /// Short system label shown as a prefix at the start of the title line
    /// (e.g. "MD", "SNES"). Resolved by the caller; placing it first keeps it
    /// always visible while the title clamps to two lines after it.
    #[prop(default = String::new())]
    system: String,
    /// System folder name for the box-art placeholder (e.g. "nintendo_snes").
    #[prop(default = String::new())]
    system_folder: String,
    box_art_url: Option<String>,
) -> impl IntoView {
    let has_art = box_art_url.is_some();
    let placeholder_name = name.clone();
    let placeholder_folder = system_folder;
    // The short system label leads the line so the 2-line clamp (which trims the
    // end) can never hide it; the title flows after and ellipsizes if too long.
    let sys_label = (!system.is_empty()).then_some(system);

    view! {
        <A href=href attr:class="scroll-card-item rom-name-link">
            {if has_art {
                view! { <img class="scroll-card-thumb" src=box_art_url loading="lazy" /> }.into_any()
            } else {
                view! {
                    <div class="scroll-card-thumb-placeholder">
                        <BoxArtPlaceholder system=placeholder_folder name=placeholder_name size="card".to_string() />
                    </div>
                }.into_any()
            }}
            <div class="scroll-card-name">
                {sys_label.map(|s| view! {
                    <span class="scroll-card-system">{s}</span>
                })}
                {name}
            </div>
        </A>
    }
}
