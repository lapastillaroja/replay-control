use crate::i18n::{Key, t, tf, use_i18n};
use leptos::prelude::*;
use replay_control_core::favorites::FavoriteImportSummary;

#[component]
pub fn FavoriteBackup() -> impl IntoView {
    let locale = use_i18n().locale;
    let selected = RwSignal::new(false);
    let input = NodeRef::<leptos::html::Input>::new();
    let summary = RwSignal::new(None::<FavoriteImportSummary>);
    let pending = RwSignal::new(false);
    let error = RwSignal::new(false);
    let transfer = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        #[cfg(feature = "hydrate")]
        if let Some(files) = input.get_untracked().and_then(|el| el.files()) {
            let commit = summary.read_untracked().is_some();
            pending.set(true);
            error.set(false);
            leptos::task::spawn_local(async move {
                match upload(files, commit).await {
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
    let disabled = move || {
        !selected.get() || pending.get() || summary.read().as_ref().is_some_and(|s| s.ready == 0)
    };
    let submit = move || {
        t(
            locale.get(),
            if summary.read().is_some() {
                Key::FavImport
            } else {
                Key::FavPreview
            },
        )
    };
    let counts = move || {
        summary.read().as_ref().map(|s| {
            tf(
                locale.get(),
                Key::FavSummary,
                &[
                    &s.ready.to_string(),
                    &s.duplicate.to_string(),
                    &s.missing.to_string(),
                    &s.conflict.to_string(),
                    &s.invalid.to_string(),
                ],
            )
        })
    };
    let missing = move || summary.read().as_ref().map(|s| s.missing_games.join(", "));
    view! {
        <details class="pl-panel fav-backup">
            <summary>{move || t(locale.get(), Key::FavBackup)}</summary>
            <p class="form-hint">{move || t(locale.get(), Key::FavHint)}</p>
            <form class="pl-tools" on:submit=transfer>
                <a href="/api/favorites/export.zip" class="form-btn form-btn-secondary" download="replay-favourites.zip">
                    {move || t(locale.get(), Key::FavExport)}
                </a>
                <input type="file" node_ref=input required multiple accept=".zip,.fav" aria-label=move || t(locale.get(), Key::FavImport)
                    disabled=move || pending.get() on:change=choose/>
                <button class="form-btn" disabled=disabled>{submit}</button>
            </form>
            <div role="status">{counts}<div class="form-hint">{missing}</div></div>
            <Show when=move || error.get()>
                <p class="error" role="alert">{move || t(locale.get(), Key::FavFail)}</p>
            </Show>
        </details>
    }
}

#[cfg(feature = "hydrate")]
async fn upload(
    files: web_sys::FileList,
    commit: bool,
) -> Result<FavoriteImportSummary, wasm_bindgen::JsValue> {
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{FormData, RequestInit, Response};
    let form = FormData::new()?;
    form.append_with_str("library", &crate::page_library_key())?;
    for index in 0..files.length() {
        let file = files.get(index).ok_or(JsValue::NULL)?;
        form.append_with_blob_and_filename(
            if commit { "import" } else { "preview" },
            file.as_ref(),
            &file.name(),
        )?;
    }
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
