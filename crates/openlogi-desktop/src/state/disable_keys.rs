//! HID++ Disable Keys live state, persistence, and write confirmation.

use gpui::{App, Context};
use openlogi_core::hid::{DisableKey, DisableKeySet, DisableKeysInfo, WriteError};
use tracing::debug;

use super::{AppState, DeviceKey, DisableKeysLoad, DisableKeysWriteStatus, Load, StateEvent};

/// Runtime write state scoped to one device.
#[derive(Debug, Default)]
pub(super) struct DisableKeysDeviceState {
    pub(super) write_status: Option<DisableKeysWriteStatus>,
}

impl AppState {
    pub(super) fn load_current_disable_keys(&mut self, cx: &mut Context<Self>) {
        let Some((key, route)) = self.current_record().and_then(|record| {
            let supported = record.capabilities?.disableable_keys;
            if supported.known().is_empty() {
                return None;
            }
            Some((record.device_key(), record.route.clone()?))
        }) else {
            return;
        };
        self.pointer
            .reads
            .ensure_disable_keys(key, route, self.ipc_sender(), cx);
    }

    pub(crate) fn retry_disable_keys_read(cx: &mut App, key: DeviceKey) {
        Self::update(cx, |state, cx| {
            state.pointer.reads.retry_disable_keys(&key);
            if let Some(runtime) = state.devices.runtime.get_mut(&key) {
                runtime.disable_keys.write_status = None;
            }
            cx.emit(StateEvent::DisableKeysChanged(key));
        });
    }

    /// Toggle one firmware-supported key for the active device.
    pub(crate) fn update_disable_key(cx: &mut App, key: DisableKey, disabled: bool) {
        Self::update(cx, |state, cx| {
            let Some(record) = state.current_record() else {
                return;
            };
            let device_key = record.device_key();
            let Some(info) = state.current_disable_keys_ready() else {
                return;
            };
            if !info.supported.contains(key) {
                debug!(?key, "unsupported Disable Keys toggle ignored");
                return;
            }
            let expected = info.disabled.known().with(key, disabled);
            if state.commit_disable_keys(expected) {
                cx.emit(StateEvent::DisableKeysChanged(device_key));
            }
        });
    }

    /// Live Disable Keys state for the active device.
    #[must_use]
    pub fn current_disable_keys_status(&self) -> DisableKeysLoad {
        self.current_record().map_or(Load::Unknown, |record| {
            self.pointer.reads.disable_keys_status(&record.device_key())
        })
    }

    #[must_use]
    fn current_disable_keys_ready(&self) -> Option<DisableKeysInfo> {
        match self.current_disable_keys_status() {
            Load::Ready(info) => Some(*info),
            Load::Unknown | Load::Loading | Load::Failed(_) | Load::Unsupported(_) => None,
        }
    }

    /// Post-write confirmation status for the active device.
    #[must_use]
    pub fn current_disable_keys_write_status(&self) -> Option<DisableKeysWriteStatus> {
        self.current_record().and_then(|record| {
            self.devices
                .runtime
                .get(&record.device_key())
                .and_then(|runtime| runtime.disable_keys.write_status)
        })
    }

    fn commit_disable_keys(&mut self, expected: DisableKeySet) -> bool {
        let Some(record) = self.current_record() else {
            return false;
        };
        let device_key = record.device_key();
        let persistent_key = record.persistent_config_key().map(str::to_string);
        let Some(route) = record.route.clone() else {
            return false;
        };
        if let Some(persistent_key) = persistent_key {
            self.config
                .edit(|config| config.set_disable_keys(&persistent_key, expected));
            if !self.persist_and_reload("Disable Keys") {
                return false;
            }
        }

        let request_id = self.next_disable_keys_write_id;
        self.next_disable_keys_write_id = self.next_disable_keys_write_id.saturating_add(1);
        self.pointer
            .reads
            .set_disable_keys_ready(&device_key, expected);
        self.devices
            .runtime
            .entry(device_key.clone())
            .or_default()
            .disable_keys
            .write_status = Some(DisableKeysWriteStatus::Applying {
            expected,
            request_id,
        });
        if !self.send_ipc(crate::services::ipc::Command::SetDisableKeys(
            route,
            expected,
            device_key.to_string(),
            request_id,
        )) && let Some(runtime) = self.devices.runtime.get_mut(&device_key)
        {
            runtime.disable_keys.write_status = Some(DisableKeysWriteStatus::Failed);
        }
        true
    }

    /// Accept a Disable Keys write result only if it belongs to the latest request.
    pub(crate) fn apply_disable_keys_write_result(
        &mut self,
        key: &str,
        request_id: u64,
        expected: DisableKeySet,
        result: Result<DisableKeySet, WriteError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let device_key = DeviceKey::from(key);
        let is_current = matches!(
            self.devices
                .runtime
                .get(&device_key)
                .and_then(|runtime| runtime.disable_keys.write_status),
            Some(DisableKeysWriteStatus::Applying {
                expected: current_expected,
                request_id: current_id,
            }) if current_id == request_id && current_expected == expected
        );
        if !is_current {
            debug!(%device_key, request_id, "stale Disable Keys write result ignored");
            return false;
        }

        match result {
            Ok(echoed) if echoed.known() == expected.known() => {
                debug!(%device_key, keys = ?echoed.known(), "Disable Keys write echoed; confirming");
            }
            Ok(echoed) => {
                debug!(%device_key, keys = ?echoed.known(), "Disable Keys write echo differed; refreshing live state");
            }
            Err(error) => {
                debug!(%device_key, ?error, "Disable Keys write failed; refreshing live state");
            }
        }
        let Some(route) = self
            .devices
            .records
            .iter()
            .find(|record| record.device_key() == device_key)
            .and_then(|record| record.route.clone())
        else {
            self.devices
                .runtime
                .entry(device_key)
                .or_default()
                .disable_keys
                .write_status = Some(DisableKeysWriteStatus::Failed);
            return true;
        };
        if !self.pointer.reads.confirm_disable_keys(
            device_key.clone(),
            route,
            request_id,
            self.ipc_sender(),
            cx,
        ) {
            self.devices
                .runtime
                .entry(device_key)
                .or_default()
                .disable_keys
                .write_status = Some(DisableKeysWriteStatus::Failed);
        }
        true
    }

    pub(crate) fn apply_disable_keys_read(&mut self, key: &DeviceKey, read_id: Option<u64>) {
        let status = self
            .devices
            .runtime
            .get(key)
            .and_then(|runtime| runtime.disable_keys.write_status);
        let Some(DisableKeysWriteStatus::Applying {
            expected,
            request_id,
        }) = status
        else {
            return;
        };
        if read_id != Some(request_id) {
            return;
        }
        let outcome =
            disable_keys_write_outcome(expected, self.pointer.reads.disable_keys_load(key));
        if let Some(outcome) = outcome {
            self.devices
                .runtime
                .entry(key.clone())
                .or_default()
                .disable_keys
                .write_status = Some(outcome);
        }
    }
}

pub(crate) fn disable_keys_write_outcome(
    expected: DisableKeySet,
    load: Option<&DisableKeysLoad>,
) -> Option<DisableKeysWriteStatus> {
    match load {
        Some(Load::Ready(info)) if info.disabled.known() == expected.known() => {
            Some(DisableKeysWriteStatus::Confirmed)
        }
        Some(Load::Ready(_) | Load::Failed(_) | Load::Unsupported(_)) => {
            Some(DisableKeysWriteStatus::Failed)
        }
        None | Some(Load::Unknown | Load::Loading) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use openlogi_core::hid::{DisableKey, DisableKeySet, DisableKeysInfo};

    use super::disable_keys_write_outcome;
    use crate::state::{DisableKeysLoad, DisableKeysWriteStatus};

    #[test]
    fn confirmation_requires_the_live_disabled_set_to_match() {
        let expected = DisableKeySet::EMPTY.with(DisableKey::CapsLock, true);
        let supported = DisableKeySet::from_bits_retain(DisableKeySet::KNOWN_MASK);
        let matching = DisableKeysLoad::Ready(Arc::new(DisableKeysInfo {
            supported,
            disabled: expected,
        }));
        let different = DisableKeysLoad::Ready(Arc::new(DisableKeysInfo {
            supported,
            disabled: DisableKeySet::EMPTY,
        }));

        assert_eq!(
            disable_keys_write_outcome(expected, Some(&matching)),
            Some(DisableKeysWriteStatus::Confirmed)
        );
        assert_eq!(
            disable_keys_write_outcome(expected, Some(&different)),
            Some(DisableKeysWriteStatus::Failed)
        );
        assert_eq!(
            disable_keys_write_outcome(expected, Some(&DisableKeysLoad::Loading)),
            None
        );
    }
}
