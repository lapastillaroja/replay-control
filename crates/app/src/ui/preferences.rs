use leptos::ev;
use leptos::prelude::*;
use leptos_router::components::A;
use replay_control_core::insiders::{Access, Interface};

use super::Preview;
use crate::i18n::{Key, t, use_i18n};
use crate::server_fns::{change_rc_insider_code, get_rc_insiders, select_interface};

#[component]
pub fn PreviewNotice() -> impl IntoView {
    let i18n = use_i18n();
    let access = expect_context::<RwSignal<Access>>();
    let modern = expect_context::<Interface>() == Interface::Modern;
    let stale = expect_context::<Preview>().stale;
    #[cfg(target_arch = "wasm32")]
    {
        let focus = window_event_listener(ev::focus, move |_| {
            leptos::task::spawn_local(async move {
                if let Ok(status) = get_rc_insiders().await {
                    access.try_set(status.access);
                }
            });
        });
        on_cleanup(move || focus.remove());
        Effect::new(move |_| {
            if let Access::Active { expires } = access.get() {
                let delay =
                    (expires as f64 * 1000.0 - js_sys::Date::now()).clamp(1000.0, 2_000_000_000.0);
                if let Ok(timer) = set_timeout_with_handle(
                    move || {
                        leptos::task::spawn_local(async move {
                            if let Ok(status) = get_rc_insiders().await {
                                access.try_set(status.access);
                            }
                        });
                    },
                    std::time::Duration::from_millis(delay as u64),
                ) {
                    on_cleanup(move || timer.clear());
                }
            }
        });
    }
    view! {
        <Show when=move || (modern || stale) && !access.get().preview_enabled()>
            <A href="/settings#settings-insiders" attr:class="preview-notice">
                {move || t(i18n.locale.get(), Key::RcPreviewEnded)}
            </A>
        </Show>
    }
}

#[component]
pub fn InterfacePicker() -> impl IntoView {
    let i18n = use_i18n();
    let interface = expect_context::<Interface>();
    let access = expect_context::<RwSignal<Access>>();
    let switch = Action::new(|modern: &bool| {
        let modern = *modern;
        async move {
            let accepted = matches!(select_interface(modern).await, Ok(true));
            #[cfg(target_arch = "wasm32")]
            if accepted {
                let _ = window().location().reload();
            }
            accepted
        }
    });
    view! {
        <div class="settings-inline-setting interface-picker">
            <h4 class="settings-setting-title">{move || t(i18n.locale.get(), Key::InterfaceTitle)}</h4>
            <div class="interface-choices">
                {[(Interface::Classic, Key::ClassicUi), (Interface::Modern, Key::ModernUi)].into_iter().map(|(choice, key)| {
                    let active = interface == choice;
                    let modern = choice == Interface::Modern;
                    view! {
                        <button type="button" aria-pressed=active.to_string()
                            disabled=move || active || switch.pending().get() || (modern && !access.get().preview_enabled())
                            on:click=move |_| { switch.dispatch(modern); }>
                            <span class="interface-sample" data-layout=choice.name() aria-hidden="true"></span>
                            {move || t(i18n.locale.get(), key)}
                        </button>
                    }
                }).collect_view()}
            </div>
            <Show when=move || !access.get().preview_enabled()>
                <A href="/settings#settings-insiders" attr:class="form-hint">{move || t(i18n.locale.get(), Key::RcPreviewLink)}</A>
            </Show>
            <Show when=move || switch.value().get() == Some(false)>
                <p class="error">{move || t(i18n.locale.get(), Key::CommonError)}</p>
            </Show>
        </div>
    }
}

#[component]
pub fn InsiderSection() -> impl IntoView {
    let i18n = use_i18n();
    let access = expect_context::<RwSignal<Access>>();
    let settings = Resource::new_blocking(|| (), |_| get_rc_insiders());
    let label = move || match access.get() {
        Access::Development => Key::RcDevelopment,
        Access::Active { .. } => Key::RcActive,
        Access::Invalid => Key::RcInvalid,
        Access::Expired => Key::RcExpired,
        Access::NotYetValid => Key::RcFuture,
        Access::Inactive => Key::RcInactive,
    };
    view! {
        <section class="settings-section" id="settings-insiders">
            <h3 class="section-title">{move || t(i18n.locale.get(), Key::RcInsiders)}</h3>
            <div class="settings-section-body">
                <p>{move || t(i18n.locale.get(), label())}</p>
                <p class="form-hint">{move || t(i18n.locale.get(), Key::RcExplanation)}</p>
                <Show when=move || access.get().preview_enabled()>
                    <A href="/settings#settings-appearance" attr:class="form-btn">{move || t(i18n.locale.get(), Key::InterfaceTitle)}</A>
                </Show>
                <Suspense fallback=|| ()>
                    {move || Suspend::new(async move {
                        let status = settings.await?;
                        let hint = if status.standalone { Key::RcLocal } else { Key::RcOwner };
                        Ok::<_, ServerFnError>(if status.can_manage {
                            view! { <ManageCode access /> }.into_any()
                        } else if status.access == Access::Development {
                            ().into_any()
                        } else {
                            view! { <p class="form-hint">{move || t(i18n.locale.get(), hint)}</p> }.into_any()
                        })
                    })}
                </Suspense>
            </div>
        </section>
    }
}

#[component]
fn ManageCode(access: RwSignal<Access>) -> impl IntoView {
    let i18n = use_i18n();
    let code = RwSignal::new(String::new());
    let save = Action::new(|value: &Option<String>| change_rc_insider_code(value.clone()));
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        save.dispatch(Some(code.get_untracked()));
        code.set(String::new());
    };
    view! {
        <form class="insider-form" on:submit=submit>
            <input type="password" autocomplete="off" maxlength="512" class="form-input" bind:value=code
                aria-label=move || t(i18n.locale.get(), Key::RcCode) placeholder=move || t(i18n.locale.get(), Key::RcCode) />
            <button class="form-btn" disabled=move || code.read().trim().is_empty() || save.pending().get()>
                {move || t(i18n.locale.get(), Key::CommonSave)}
            </button>
            <Show when=move || access.get() != Access::Inactive>
                <button type="button" class="form-btn form-btn-secondary" disabled=move || save.pending().get()
                    on:click=move |_| { save.dispatch(None); }>
                    {move || t(i18n.locale.get(), Key::RcRemove)}
                </button>
            </Show>
            <Show when=move || save.value().read().as_ref().is_some_and(|r| !matches!(r, Ok(true)))>
                <p class="error">{move || t(i18n.locale.get(), Key::RcInvalid)}</p>
            </Show>
        </form>
    }
}
