use super::*;
use crate::server_fns::{CoverChoice, artwork_urls};
use replay_control_core::systems::system_display_name;
#[cfg(feature = "hydrate")]
use web_sys::{HtmlInputElement, Url};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Covers,
    Icons,
    Upload,
}

fn mode(art: &Artwork) -> Mode {
    match art {
        Artwork::Systems | Artwork::Icon(_) => Mode::Icons,
        Artwork::Upload => Mode::Upload,
        _ => Mode::Covers,
    }
}

#[component]
pub(super) fn ArtworkOptions(
    id: StoredValue<String>,
    editor: Editor,
    choices: Vec<CoverChoice>,
    systems: Vec<(String, usize)>,
    current: Artwork,
) -> AnyView {
    let insider = playlists().access;
    let saved = StoredValue::new(current.clone());
    let draft = RwSignal::new(current);
    let selected = move || mode(&draft.read());
    let choices = StoredValue::new(choices);
    let systems = StoredValue::new(systems);
    let file = RwSignal::new(None::<String>);
    let locale = use_i18n().locale;
    let changed = move || file.read().is_some() || saved.with_value(|art| art != &*draft.read());
    let fallback = move || match &*draft.read() {
        Artwork::Icon(id) => !systems.with_value(|s| s.iter().any(|(system, _)| system == id)),
        art => art
            .pin()
            .is_some_and(|pin| !choices.with_value(|list| list.iter().any(|c| &c.key == pin))),
    };
    let preview = move || {
        let art = draft.get();
        let covers = if art == Artwork::Upload {
            file.get()
                .into_iter()
                .chain(saved.with_value(|old| {
                    (*old == Artwork::Upload)
                        .then(|| format!("/api/playlists/{}/art", id.get_value()))
                }))
                .take(1)
                .collect()
        } else {
            artwork_urls(
                &art,
                &id.get_value(),
                &systems.read_value(),
                choices
                    .read_value()
                    .iter()
                    .map(|c| (&c.key, c.url.as_str())),
            )
        };
        view! {<Art covers artwork=art/>}
    };
    let modes = [
        (Mode::Covers, Key::PlCovers, ActionIcon::Covers),
        (Mode::Icons, Key::PlIcons, ActionIcon::Systems),
        (Mode::Upload, Key::PlUpload, ActionIcon::Upload),
    ];
    let select = move |target| {
        if selected() == target {
            return;
        }
        let value = saved.with_value(|old| {
            if mode(old) == target {
                old.clone()
            } else {
                match target {
                    Mode::Covers => Artwork::Automatic,
                    Mode::Icons => Artwork::Systems,
                    Mode::Upload => Artwork::Upload,
                }
            }
        });
        draft.set(value);
    };
    let save = move |_| editor.run(&id.get_value(), Edit::Artwork(draft.get_untracked()));
    let reset = move |_| editor.run(&id.get_value(), Edit::Artwork(Artwork::Automatic));
    view! {
        <section class="pl-panel pl-art-options">
            <strong>{label(Key::PlArt)}</strong>
            <Show when=move||insider.get().is_insider() fallback=move||view!{
                <div class="pl-tools">
                    <Show when=move || saved.with_value(|art| *art != Artwork::Automatic)
                        fallback=move || view! { <span class="form-hint">{label(Key::PlAuto)}</span> }>
                        <button class="form-btn form-btn-secondary" on:click=reset>{label(Key::PlAuto)}</button>
                    </Show>
                    <A href="/settings#settings-insiders" attr:class="insider-link">{label(Key::PlCustomArt)}</A>
                </div>
            }>
                <div class="pl-art-editor">
                    <div class="pl-preview">
                        {preview}
                        <small role="status">{move||t(locale.get(), if changed(){Key::PlPending}else{Key::PlSaved})}</small>
                        <Show when=fallback><small>{label(Key::PlFallback)}</small></Show>
                    </div>
                    <div class="pl-design">
                        <fieldset class="group-choices pl-segment"><legend>{label(Key::PlSource)}</legend>
                            {modes.into_iter().map(|(target,key,icon)|view!{
                                <button title=label(key) aria-label=label(key) aria-pressed=move||(selected()==target).to_string() on:click=move |_|select(target)>{action(icon,key)}</button>
                            }).collect_view()}
                        </fieldset>
                        <Show when=move||selected()==Mode::Covers><Covers draft choices/></Show>
                        <Show when=move||selected()==Mode::Icons>
                            <small>{label(Key::PlIconHint)}</small>
                            <div class="collection-views pl-choices">
                                <button aria-pressed=move||(draft.get()==Artwork::Systems).to_string() on:click=move |_|draft.set(Artwork::Systems)>{label(Key::PlAuto)}</button>
                                {systems.read_value().iter().map(|(system,count)|{
                                    let title=system_display_name(system);
                                    let src=format!("/static/icons/systems/{system}.png");
                                    let icon=StoredValue::new(Artwork::Icon(system.clone()));
                                    view!{<button aria-pressed=move||(draft.get()==icon.get_value()).to_string() on:click=move |_|draft.set(icon.get_value())>
                                        <img src=src alt="" loading="lazy"/>{title}" · "{*count}
                                    </button>}
                                }).collect_view()}
                            </div>
                        </Show>
                        <Show when=move||selected()==Mode::Upload fallback=move||view!{
                            <div class="pl-tools">
                                <button title=label(Key::CommonSave) aria-label=label(Key::CommonSave) class="form-btn pl-primary" disabled=move||!changed()||fallback()||editor.save.pending().get() on:click=save>{action(ActionIcon::Save,Key::CommonSave)}</button>
                                <Show when=changed><button class="form-btn form-btn-secondary" on:click=move |_|draft.set(saved.get_value())>{label(Key::CommonCancel)}</button></Show>
                            </div>
                        }>
                            <Upload id file/>
                        </Show>
                    </div>
                </div>
            </Show>
        </section>
    }.into_any()
}

#[component]
fn Covers(draft: RwSignal<Artwork>, choices: StoredValue<Vec<CoverChoice>>) -> AnyView {
    let filter = RwSignal::new(String::new());
    let layouts = [
        (Key::PlStack, ActionIcon::Stack),
        (Key::PlFeatured, ActionIcon::Featured),
        (Key::PlPanorama, ActionIcon::Panorama),
    ];
    let layout = move |key| {
        let pin = draft.read().pin().cloned();
        match key {
            Key::PlFeatured => Artwork::Featured(pin),
            Key::PlPanorama => Artwork::Panorama(pin),
            _ => Artwork::Automatic.with_pin(pin),
        }
    };
    let more = RwSignal::new(32usize);
    let results = Memo::new(move |_| {
        let term = filter.read().trim().to_lowercase();
        choices
            .read_value()
            .iter()
            .enumerate()
            .filter_map(|(index, c)| c.title.to_lowercase().contains(&term).then_some(index))
            .collect::<Vec<_>>()
    });
    let has_more = move || results.read().len() > more.get();
    let visible_choices = move || {
        results
            .read()
            .iter()
            .take(more.get())
            .copied()
            .collect::<Vec<_>>()
    };
    let pick = move |pin| draft.update(|art| *art = art.with_pin(pin));
    view! {
        <fieldset class="group-choices pl-segment"><legend>{label(Key::PlLayout)}</legend>
            {layouts.into_iter().map(|(key,icon)|view!{
                <button title=label(key) aria-label=label(key) aria-pressed=move||(draft.get()==layout(key)).to_string() on:click=move |_|draft.set(layout(key))>{action(icon,key)}</button>
            }).collect_view()}
        </fieldset>
        <strong>{label(Key::PlFront)}</strong>
        <small>{label(Key::PlCoverHint)}</small>
        <input type="search" class="form-input" placeholder=label(Key::PlFind) aria-label=label(Key::PlFind) bind:value=filter/>
        <div class="collection-views pl-choices">
            <button aria-pressed=move||draft.read().pin().is_none().to_string() on:click=move |_|pick(None)>{label(Key::PlAuto)}</button>
            <For each=visible_choices key=|index|*index let:index>
                {let choice=&choices.read_value()[index];
                let game=StoredValue::new(choice.key.clone());
                view!{<button aria-pressed=move||game.with_value(|key|(draft.read().pin()==Some(key)).to_string()) on:click=move |_|pick(Some(game.get_value()))>
                    <img src=choice.url.clone() loading="lazy" alt=""/>
                    <span>{choice.title.clone()}<small>{system_display_name(&choice.key.system)}</small></span>
                </button>}}
            </For>
            <Show when=move||results.read().is_empty()><small>{label(Key::PlNoCovers)}</small></Show>
            <Show when=has_more><button class="form-btn form-btn-secondary" on:click=move |_|more.update(|n|*n+=32)>{label(Key::PlMore)}</button></Show>
        </div>
    }.into_any()
}

#[component]
fn Upload(id: StoredValue<String>, file: RwSignal<Option<String>>) -> AnyView {
    let clear = move || {
        if let Some(_url) = file.get_untracked() {
            #[cfg(feature = "hydrate")]
            let _ = Url::revoke_object_url(&_url);
            file.set(None);
        }
    };
    on_cleanup(clear);
    let choose = move |_event: leptos::ev::Event| {
        clear();
        #[cfg(feature = "hydrate")]
        if let Some(image) = event_target::<HtmlInputElement>(&_event)
            .files()
            .and_then(|files| files.get(0))
            && let Ok(url) = Url::create_object_url_with_blob(&image)
        {
            file.set(Some(url));
        }
    };
    view! {
        <form class="pl-tools pl-upload" method="post" action=format!("/api/playlists/{}/art",id.get_value()) enctype="multipart/form-data">
            <input type="hidden" name="library" value=crate::page_library_key()/>
            <small>{label(Key::PlFiles)}</small>
            <input type="file" name="image" required accept="image/jpeg,image/png,image/webp" aria-label=label(Key::PlUpload) on:change=choose/>
            <button title=label(Key::PlUpload) aria-label=label(Key::PlUpload) class="form-btn pl-primary" disabled=move||file.read().is_none()>{action(ActionIcon::Upload,Key::PlUpload)}</button>
        </form>
    }.into_any()
}
