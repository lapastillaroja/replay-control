pub mod classic;
pub mod modern;
mod preferences;
pub use preferences::{InsiderRefresh, InsiderSection, InterfacePicker};

use leptos::prelude::*;
use replay_control_core::insiders::{Access, Interface};

#[derive(Default, Clone, Copy)]
pub struct InitialInterface {
    pub choice: Interface,
    pub access: Access,
}

pub fn provide_interface() {
    #[cfg(target_arch = "wasm32")]
    let initial = {
        let root = document().document_element().expect("document root");
        let choice = Interface::resolve(&root.get_attribute("data-interface").unwrap_or_default());
        let access = root
            .get_attribute("data-insiders")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        InitialInterface { choice, access }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let initial = use_context::<InitialInterface>().unwrap_or_default();
    provide_context(initial.choice);
    provide_context(RwSignal::new(initial.access));
}

#[component]
pub fn Layout(children: Children) -> impl IntoView {
    let interface = expect_context::<Interface>();
    match interface {
        Interface::Classic => classic::Layout(classic::LayoutProps { children }).into_any(),
        Interface::Modern => modern::Layout(modern::LayoutProps { children }).into_any(),
    }
}
