use crate::components::game_list_item::FavoriteChanges;
use crate::components::search_params::Scope;
use crate::i18n::{Key, Locale, t, tf, use_i18n};
use crate::server_fns::{CollectionSummary, get_collection};
use crate::util::format_elapsed_short;
use leptos::prelude::*;
use replay_control_core::collection::Collection;
use replay_control_core::systems::find_system;

#[component]
pub fn CollectionHeader(scope: RwSignal<Scope>) -> impl IntoView {
    let i18n = use_i18n();
    let topic = Memo::new(move |_| scope.read().collection());
    let changes = expect_context::<FavoriteChanges>();
    let details = Resource::new(
        move || (topic.get(), i18n.locale.get(), changes.0.get()),
        |(topic, locale, _)| async move {
            let topic = topic?;
            let (system, developer, board) = match &topic {
                Collection::System(id) => (id.clone(), String::new(), String::new()),
                Collection::Developer(name) => (String::new(), name.clone(), String::new()),
                Collection::Board(board) => {
                    (String::new(), String::new(), board.as_tag().to_owned())
                }
            };
            let summary = get_collection(system, developer, board, locale.code().into())
                .await
                .ok()?;
            Some((topic, locale.code().to_string(), summary))
        },
    );
    let title = move || {
        topic.get().map(|topic| {
            let logo = match &topic {
                Collection::System(id) => find_system(id)
                    .map(|sys| format!("/static/icons/systems/{}.png", sys.folder_name)),
                _ => None,
            };
            view! {
                <div class="collection-heading">
                    {logo.map(|src|view!{<img src=src alt="" />})}
                    <h1>{topic.label()}</h1>
                    {topic.manufacturer().map(|name|view!{<span>{name}</span>})}
                </div>
            }
        })
    };
    let info = move || {
        Suspend::new(async move {
            let (key, language, summary) = details.await?;
            let locale = i18n.locale.get();
            (Some(key) == topic.get() && language == locale.code())
                .then(|| view! {<CollectionDetails summary locale scope />})
        })
    };
    view! {
        <section class:collection-header=move || topic.read().is_some() hidden=move || topic.read().is_none()>
            {title}
            <Suspense>{info}</Suspense>
        </section>
    }
}

#[component]
fn CollectionDetails(
    summary: CollectionSummary,
    locale: Locale,
    scope: RwSignal<Scope>,
) -> impl IntoView {
    let games = tf(locale, Key::CountGames, &[&summary.games.to_string()]);
    let favorites = tf(
        locale,
        Key::CountFavorites,
        &[&summary.favorites.to_string()],
    );
    let time = summary.playtime.map(|seconds| {
        format!(
            "{} · {}",
            t(locale, Key::GameDetailPlaytime),
            format_elapsed_short(seconds)
        )
    });
    let expanded = RwSignal::new(false);
    let toggle = move |_| expanded.update(|open| *open = !*open);
    let indicator = move || if expanded.get() { " ▴" } else { " ▾" };
    let article = summary.article.map(|article| view! {
        <div class="collection-about" class:expanded=move || expanded.get()>
            <button aria-expanded=move || expanded.get().to_string() on:click=toggle>
                {t(locale,Key::CollectionAbout)}{indicator}
            </button>
            <p>{article.text}</p>
            <small>
                <a href=article.url target="_blank" rel="noopener noreferrer">"Wikipedia ↗"</a>
                " · "
                <a href="https://creativecommons.org/licenses/by-sa/4.0/" target="_blank" rel="noopener noreferrer">"CC BY-SA 4.0"</a>
            </small>
        </div>
    });
    let related = summary
        .related
        .into_iter()
        .map(|topic| {
            let label = topic.label();
            let add = move |_| scope.update(|filters| filters.add_collection(&topic));
            view! {
                <button type="button" class="discover-link" on:click=add>"＋ "{label}</button>
            }
        })
        .collect_view();
    view! {
        <div class="collection-counts"><span>{games}</span><span>{favorites}</span>{time.map(|value|view!{<span>{value}</span>})}</div>
        {article}
        <div class="discover-links">{related}</div>
    }
}
