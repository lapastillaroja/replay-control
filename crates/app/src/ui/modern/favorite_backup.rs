use crate::i18n::{Key, t, tf, use_i18n};
use leptos::prelude::*;
use leptos_router::components::A;
use replay_control_core::insiders::Access;

#[component]
pub fn FavoriteBackup() -> impl IntoView {
    let access = expect_context::<RwSignal<Access>>();
    let locale = use_i18n().locale;
    let insider = move || access.get().is_insider();
    view! {
        <details class="pl-panel fav-backup">
            <summary>
                {move || t(locale.get(), Key::FavBackup)}
                <Show when=move || !insider()>
                    <span class="form-hint">{move || t(locale.get(), Key::RcInsiders)}</span>
                </Show>
            </summary>
            <p class="form-hint">{move || t(locale.get(), Key::FavHint)}</p>
            <Show when=insider fallback=move || view! {
                <A href="/settings#settings-insiders" attr:class="insider-link">
                    {move || t(locale.get(), Key::RcSettings)}
                </A>
            }>
                <BackupControls/>
            </Show>
        </details>
    }
}

#[component]
fn BackupControls() -> impl IntoView {
    let locale = use_i18n().locale;
    let selected = RwSignal::new(false);
    let input = NodeRef::<leptos::html::Input>::new();
    let summary = RwSignal::new(None::<[usize; 4]>);
    let pending = RwSignal::new(false);
    let error = RwSignal::new(false);
    let transfer = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        #[cfg(feature = "hydrate")]
        if let Some(file) = input
            .get_untracked()
            .and_then(|el| el.files())
            .and_then(|files| files.get(0))
        {
            let commit = summary.read_untracked().is_some();
            pending.set(true);
            error.set(false);
            leptos::task::spawn_local(async move {
                match upload(file, commit).await {
                    Ok(_) if commit => {
                        let _ = window().location().reload();
                    }
                    Ok(counts) => {
                        summary.try_set(Some(counts));
                    }
                    Err(_) => {
                        error.try_set(true);
                    }
                }
                pending.try_set(false);
            });
        }
    };
    let choose = move |event: leptos::ev::Event| {
        selected.set(!event_target_value(&event).is_empty());
        summary.set(None);
        error.set(false);
    };
    let disabled =
        move || !selected.get() || pending.get() || summary.get().is_some_and(|s| s[0] == 0);
    let submit = move || {
        t(
            locale.get(),
            if summary.get().is_some() {
                Key::FavImport
            } else {
                Key::FavPreview
            },
        )
    };
    let counts = move || {
        summary.get().map(|s| {
            tf(
                locale.get(),
                Key::FavSummary,
                &[
                    &s[0].to_string(),
                    &s[1].to_string(),
                    &s[2].to_string(),
                    &s[3].to_string(),
                ],
            )
        })
    };
    view! {
        <form class="pl-tools" on:submit=transfer>
            <a href="/api/favorites/export.zip" class="form-btn form-btn-secondary" download="replay-favourites.zip">
                {move || t(locale.get(), Key::FavExport)}
            </a>
            <input type="file" node_ref=input required accept=".zip" aria-label=move || t(locale.get(), Key::FavImport)
                disabled=move || pending.get() on:change=choose/>
            <button class="form-btn" disabled=disabled>{submit}</button>
        </form>
        <div role="status">{counts}</div>
        <Show when=move || error.get()>
            <p class="error" role="alert">{move || t(locale.get(), Key::FavFail)}</p>
        </Show>
    }
}

#[cfg(feature = "hydrate")]
async fn upload(file: web_sys::File, commit: bool) -> Result<[usize; 4], wasm_bindgen::JsValue> {
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{FormData, RequestInit, Response};
    let form = FormData::new()?;
    form.append_with_str("library", &crate::page_library_key())?;
    form.append_with_blob_and_filename(
        if commit { "import" } else { "preview" },
        file.as_ref(),
        &file.name(),
    )?;
    let init = RequestInit::new();
    init.set_method("POST");
    init.set_body(&form);
    let response: Response =
        JsFuture::from(window().fetch_with_str_and_init("/api/favorites/import", &init))
            .await?
            .dyn_into()?;
    if !response.ok() {
        return Err(JsValue::NULL);
    }
    let text = JsFuture::from(response.text()?)
        .await?
        .as_string()
        .ok_or(JsValue::NULL)?;
    serde_json::from_str(&text).map_err(|_| JsValue::NULL)
}
