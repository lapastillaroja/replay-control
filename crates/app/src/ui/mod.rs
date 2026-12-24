pub mod classic;
pub mod modern;
mod preferences;
pub use preferences::{InsiderSection, InterfacePicker, PreviewNotice};

use leptos::prelude::*;
use replay_control_core::insiders::{Access, Interface};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy)]
pub struct InitialInterface {
    pub choice: Interface,
    pub access: Access,
    pub stale: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize, Default)]
pub struct Preview {
    pub access: Access,
    pub stale: bool,
}

#[cfg(feature = "ssr")]
impl InitialInterface {
    pub fn preview(&self) -> String {
        serde_json::to_string(&Preview {
            access: self.access,
            stale: self.stale,
        })
        .unwrap_or_default()
    }
}

pub fn provide_interface() {
    #[cfg(target_arch = "wasm32")]
    let initial = {
        let root = document().document_element().expect("document root");
        let choice = match root.get_attribute("data-interface").as_deref() {
            Some("modern") => Interface::Modern,
            _ => Interface::Classic,
        };
        let preview = root
            .get_attribute("data-preview")
            .and_then(|s| serde_json::from_str::<Preview>(&s).ok())
            .unwrap_or_default();
        InitialInterface {
            choice,
            access: preview.access,
            stale: preview.stale,
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let initial = use_context::<InitialInterface>().unwrap_or_default();
    provide_context(initial.choice);
    provide_context(RwSignal::new(initial.access));
    provide_context(Preview {
        access: initial.access,
        stale: initial.stale,
    });
}

#[component]
pub fn Layout(children: Children) -> impl IntoView {
    let interface = expect_context::<Interface>();
    match interface {
        Interface::Classic => classic::Layout(classic::LayoutProps { children }).into_any(),
        Interface::Modern => modern::Layout(modern::LayoutProps { children }).into_any(),
    }
}

#[component]
pub fn HomeShortcuts() -> impl IntoView {
    (expect_context::<Interface>() == Interface::Modern)
        .then(|| view! { <modern::HomeShortcuts /> })
}
