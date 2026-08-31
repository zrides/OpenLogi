//! HID++ Disable Keys controls for supported keyboards.

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Render, Styled, Subscription, Window, div,
};
use gpui_component::{Disableable as _, Icon, Selectable as _, h_flex, v_flex};
use openlogi_core::hid::{DisableKey, DisableKeysInfo};

use crate::state::{AppState, DeviceKey, DisableKeysLoad, DisableKeysWriteStatus, StateEvent};
use crate::ui::components::{PanelCard, Toggle};
use crate::ui::section::section_label;
use crate::ui::status::{retry_line, status_line};
use crate::ui::theme::{self, Palette, Typography as _};

/// Live, capability-gated key suppression controls.
pub struct DisableKeysPanel {
    _state_obs: Subscription,
}

impl DisableKeysPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let state_obs = cx.subscribe(&AppState::global(cx), |_, _, event: &StateEvent, cx| {
            let relevant = match event {
                StateEvent::InventoryChanged | StateEvent::DeviceSelected(_) => true,
                StateEvent::DisableKeysChanged(key) => AppState::try_read(cx)
                    .and_then(AppState::current_record)
                    .is_some_and(|record| record.device_key() == *key),
                _ => false,
            };
            if relevant {
                cx.notify();
            }
        });
        Self {
            _state_obs: state_obs,
        }
    }

    fn ready_body(info: DisableKeysInfo, applying: bool, pal: Palette) -> gpui::Div {
        v_flex()
            .w_full()
            .gap_3()
            .child(div().text_body().text_color(pal.text_muted).child(tr!(
                "Prevent selected lock and system keys from sending input."
            )))
            .children(
                DisableKey::ALL
                    .into_iter()
                    .filter(|key| info.supported.contains(*key))
                    .map(|key| disable_key_row(key, info.disabled.contains(key), applying, pal)),
            )
    }
}

impl Render for DisableKeysPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = theme::palette(cx);
        let (key, status, reachable) = AppState::try_read(cx)
            .and_then(|state| {
                let record = state.current_record()?;
                let key = record.device_key();
                Some((
                    Some(key.clone()),
                    state.current_disable_keys_status(),
                    record.route.is_some(),
                ))
            })
            .unwrap_or((None, DisableKeysLoad::Unknown, false));
        let write_status =
            AppState::try_read(cx).and_then(AppState::current_disable_keys_write_status);
        let applying = matches!(write_status, Some(DisableKeysWriteStatus::Applying { .. }));

        let content: AnyElement = match status {
            DisableKeysLoad::Ready(info) => {
                Self::ready_body(*info, applying, pal).into_any_element()
            }
            DisableKeysLoad::Loading | DisableKeysLoad::Unknown if !reachable => {
                status_line(tr!("Device offline — Disable Keys unavailable."), pal)
                    .into_any_element()
            }
            DisableKeysLoad::Loading | DisableKeysLoad::Unknown => {
                status_line(tr!("Reading Disable Keys settings…"), pal).into_any_element()
            }
            DisableKeysLoad::Failed(_) => retry_line(
                "disable-keys-retry",
                tr!("Couldn't read Disable Keys — click to retry."),
                pal,
                retry_disable_keys_closure(key.clone()),
            )
            .into_any_element(),
            DisableKeysLoad::Unsupported(_) => {
                status_line(tr!("This device does not support Disable Keys."), pal)
                    .into_any_element()
            }
        };

        let feedback = disable_keys_write_feedback(write_status, key, pal);
        PanelCard::new(
            tr!("Disable keys"),
            Icon::empty().path("action-icons/keyboard.svg"),
            v_flex().gap_3().w_full().child(content).children(feedback),
        )
    }
}

fn disable_key_row(key: DisableKey, disabled: bool, applying: bool, pal: Palette) -> gpui::Div {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_4()
        .child(section_label(disable_key_label(key), pal))
        .child(
            Toggle::new(disable_key_id(key))
                .selected(disabled)
                .disabled(applying)
                .on_change(move |disabled, _window, cx| {
                    AppState::update_disable_key(cx, key, *disabled);
                }),
        )
}

fn disable_key_label(key: DisableKey) -> gpui::SharedString {
    match key {
        DisableKey::CapsLock => tr!("Caps Lock"),
        DisableKey::NumLock => tr!("Num Lock"),
        DisableKey::ScrollLock => tr!("Scroll Lock"),
        DisableKey::Insert => tr!("Insert"),
        DisableKey::Windows => tr!("Windows / Start"),
    }
}

const fn disable_key_id(key: DisableKey) -> &'static str {
    match key {
        DisableKey::CapsLock => "disable-key-caps-lock",
        DisableKey::NumLock => "disable-key-num-lock",
        DisableKey::ScrollLock => "disable-key-scroll-lock",
        DisableKey::Insert => "disable-key-insert",
        DisableKey::Windows => "disable-key-windows",
    }
}

fn retry_disable_keys_closure(key: Option<DeviceKey>) -> impl Fn(&mut App) + 'static {
    move |cx| {
        if let Some(key) = &key {
            AppState::retry_disable_keys_read(cx, key.clone());
        }
    }
}

fn disable_keys_write_feedback(
    status: Option<DisableKeysWriteStatus>,
    key: Option<DeviceKey>,
    pal: Palette,
) -> Option<AnyElement> {
    match status {
        Some(DisableKeysWriteStatus::Applying { .. }) => {
            Some(status_line(tr!("Applying Disable Keys setting…"), pal).into_any_element())
        }
        Some(DisableKeysWriteStatus::Confirmed) => {
            Some(status_line(tr!("Done"), pal).into_any_element())
        }
        Some(DisableKeysWriteStatus::Failed) => Some(
            retry_line(
                "disable-keys-confirm-retry",
                tr!("Couldn't confirm Disable Keys — click to retry."),
                pal,
                retry_disable_keys_closure(key),
            )
            .into_any_element(),
        ),
        None => None,
    }
}
