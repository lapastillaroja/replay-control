use crate::i18n::{Key, t, use_i18n};
use crate::pages::settings::{
    AccessSection, AppearanceSection, DeviceNetworkSection, LibraryGamesSection, ReplayOsSection,
    SECTION_APPEARANCE, SECTIONS, SystemSection, UpdatesSection,
};
use crate::ui::InsiderSection;
use leptos::prelude::*;
#[cfg(feature = "hydrate")]
use leptos_router::hooks::use_location;

#[component]
pub fn Settings() -> impl IntoView {
    let i18n = use_i18n();
    let active_section = RwSignal::new(SECTION_APPEARANCE.to_string());

    view! {
        <div class="page settings-page">
            <h2 class="page-title">{move || t(i18n.locale.get(), Key::SettingsTitle)}</h2>

            <div class="settings-layout">
                <SettingsSidebar active_section />
                <div class="settings-content">
                    <AppearanceSection />
                    <LibraryGamesSection />
                    <DeviceNetworkSection />
                    <AccessSection />
                    <ReplayOsSection />
                    <UpdatesSection />
                    <SystemSection />
                    <InsiderSection />
                </div>
            </div>
        </div>

        <ScrollSpy active_section />
    }
}

// ── Sidebar ─────────────────────────────────────────────────────

#[component]
fn SettingsSidebar(active_section: RwSignal<String>) -> impl IntoView {
    let i18n = use_i18n();

    view! {
        <nav class="settings-sidebar">
            {SECTIONS.into_iter().map(|(id, label_key)| {
                let class = move || {
                    if active_section.read().as_str() == id {
                        "settings-sidebar-item active"
                    } else {
                        "settings-sidebar-item"
                    }
                };

                let on_click = move |ev: leptos::ev::MouseEvent| {
                    ev.prevent_default();
                    #[cfg(feature = "hydrate")]
                    {
                        if let Some(el) = web_sys::window()
                            .and_then(|w| w.document())
                            .and_then(|doc| doc.get_element_by_id(id))
                        {
                            let opts = web_sys::ScrollIntoViewOptions::new();
                            opts.set_behavior(web_sys::ScrollBehavior::Smooth);
                            opts.set_block(web_sys::ScrollLogicalPosition::Start);
                            el.scroll_into_view_with_scroll_into_view_options(&opts);
                        }
                    }
                };

                view! {
                    <a href=format!("#{id}") class=class on:click=on_click>
                        {move || t(i18n.locale.get(), label_key)}
                    </a>
                }
            }).collect::<Vec<_>>()}
        </nav>
    }
}

// ── Scroll-spy (hydrate only) ───────────────────────────────────

#[component]
fn ScrollSpy(#[allow(unused_variables)] active_section: RwSignal<String>) -> impl IntoView {
    #[cfg(feature = "hydrate")]
    {
        use wasm_bindgen::prelude::*;

        // Set up IntersectionObserver once on mount.
        // Deferred via requestAnimationFrame because Effect::new runs before
        // the component's DOM nodes are inserted into the document.  On SSR
        // hydration the elements already exist, but on client-side navigation
        // they don't yet — so getElementById would return None for every
        // section and the observer would observe nothing.
        Effect::new(move || {
            let Some(window) = web_sys::window() else {
                return;
            };

            let setup = Closure::<dyn FnMut()>::new(move || {
                let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                    return;
                };

                let callback = Closure::<dyn Fn(js_sys::Array, web_sys::IntersectionObserver)>::new(
                    move |entries: js_sys::Array, _observer: web_sys::IntersectionObserver| {
                        for entry in entries.iter() {
                            let entry: web_sys::IntersectionObserverEntry =
                                JsCast::unchecked_into(entry);
                            if entry.is_intersecting()
                                && let Some(target) = entry.target().get_attribute("id")
                            {
                                active_section.set(target);
                            }
                        }
                    },
                );

                let options = web_sys::IntersectionObserverInit::new();
                options.set_threshold(&JsValue::from_f64(0.1));
                options.set_root_margin("-10% 0px -80% 0px");

                if let Ok(obs) = web_sys::IntersectionObserver::new_with_options(
                    callback.as_ref().unchecked_ref(),
                    &options,
                ) {
                    for (id, _) in SECTIONS {
                        if let Some(el) = doc.get_element_by_id(id) {
                            obs.observe(&el);
                        }
                    }
                    std::mem::forget(obs);
                }

                callback.forget();
            });

            let _ = window.request_animation_frame(setup.as_ref().unchecked_ref());
            setup.forget();
        });

        // Re-check visible section on route changes (back-navigation from sub-pages).
        // IntersectionObserver doesn't fire for elements already in the viewport.
        let pathname = use_location().pathname;
        Effect::new(move || {
            let path = pathname.get();
            if path != "/settings" {
                return;
            }

            let Some(window) = web_sys::window() else {
                return;
            };
            let Some(_doc) = window.document() else {
                return;
            };

            let raf_callback = Closure::<dyn Fn()>::new(move || {
                let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                    return;
                };
                let vh = web_sys::window()
                    .and_then(|w| w.inner_height().ok())
                    .and_then(|v| v.as_f64())
                    .unwrap_or(800.0);
                let threshold_top = vh * 0.1;
                let threshold_bottom = vh * 0.2;
                for (id, _) in SECTIONS {
                    if let Some(el) = doc.get_element_by_id(id) {
                        let get_rect: js_sys::Function = match js_sys::Reflect::get(
                            &el,
                            &JsValue::from_str("getBoundingClientRect"),
                        )
                        .ok()
                        .and_then(|v| v.dyn_into().ok())
                        {
                            Some(f) => f,
                            None => continue,
                        };
                        let rect = get_rect.call0(&el).unwrap_or(JsValue::UNDEFINED);
                        let top = js_sys::Reflect::get(&rect, &JsValue::from_str("top"))
                            .ok()
                            .and_then(|v| v.as_f64())
                            .unwrap_or(f64::MAX);
                        let bottom = js_sys::Reflect::get(&rect, &JsValue::from_str("bottom"))
                            .ok()
                            .and_then(|v| v.as_f64())
                            .unwrap_or(f64::MIN);
                        if top < threshold_bottom && bottom > threshold_top {
                            active_section.set(id.to_string());
                            break;
                        }
                    }
                }
            });
            let _ = window.request_animation_frame(raf_callback.as_ref().unchecked_ref());
            raf_callback.forget();
        });
    }
}
