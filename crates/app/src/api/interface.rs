use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts};
use axum::response::{Html, IntoResponse, Redirect, Response};
use leptos::prelude::{provide_context, use_context};
use leptos_axum::ResponseOptions;
use replay_control_core::insiders::Interface;

use super::{AppState, auth_gate::passes_csrf_origin_check};
use crate::i18n::{Key, resolve_locale_from_accept_language, t};

fn cookie(state: &AppState, choice: Interface) -> HeaderValue {
    let secure = if state.auth.cookie_policy.secure_attribute() {
        "; Secure"
    } else {
        ""
    };
    let (value, age) = match choice {
        Interface::Modern => ("modern", 31536000),
        Interface::Classic => ("", 0),
    };
    HeaderValue::from_str(&format!(
        "rc_ui={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{secure}"
    ))
    .expect("fixed cookie format")
}

pub(super) fn provide_interface(state: &AppState) {
    let Some(parts) = use_context::<Parts>() else {
        return;
    };
    let preference = parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|line| line.split(';'))
        .find_map(|pair| pair.trim().strip_prefix("rc_ui="))
        .unwrap_or_default();
    let access = state.insiders.status();
    let choice = Interface::resolve(preference, access);
    let stale = preference == "modern" && choice == Interface::Classic;
    if let Some(response) = use_context::<ResponseOptions>() {
        response.insert_header(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
        if stale {
            response.append_header(header::SET_COOKIE, cookie(state, Interface::Classic));
        }
    }
    provide_context(crate::ui::InitialInterface {
        choice,
        access,
        stale,
    });
}

pub(super) async fn recovery(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let locale = state
        .prefs
        .read()
        .expect("preferences")
        .locale
        .unwrap_or_else(|| resolve_locale_from_accept_language(&headers));
    let label = t(locale, Key::UseClassic);
    (
        [
            (header::CACHE_CONTROL, "private, no-store"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; form-action 'self'; frame-ancestors 'none'",
            ),
        ],
        Html(format!(
            r#"<!doctype html><html lang="{}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Replay Control</title><h1>Replay Control</h1><form action="/interface" method="post"><button>{label}</button></form></html>"#,
            locale.code()
        )),
    )
}

pub(super) async fn reset(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !passes_csrf_origin_check(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    (
        [(header::SET_COOKIE, cookie(&state, Interface::Classic))],
        Redirect::to("/settings#settings-appearance"),
    )
        .into_response()
}

pub(crate) fn select(state: &AppState, modern: bool) -> bool {
    let (Some(parts), Some(response)) = (use_context::<Parts>(), use_context::<ResponseOptions>())
    else {
        return false;
    };
    if !passes_csrf_origin_check(&parts.headers)
        || (modern && !state.insiders.status().preview_enabled())
    {
        return false;
    }
    let choice = if modern {
        Interface::Modern
    } else {
        Interface::Classic
    };
    response.append_header(header::SET_COOKIE, cookie(state, choice));
    true
}
