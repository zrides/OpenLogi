//! HID++ Disable Keys (`0x4521`) reads and writes.

use std::sync::Arc;

use hidpp::{
    channel::HidppChannel,
    device::Device,
    feature::disable_keys::{DisableKeysFeature, DisableableKeys},
};
use openlogi_core::hid::{DisableKeySet, DisableKeysInfo};
use tracing::debug;

use crate::SharedChannel;
use crate::backend::HidBackend;
use crate::channel::route::DeviceRoute;

use super::{HidppOperation, WriteError, classify_hidpp_error, open_feature, with_route};

const FEATURE_ID: u16 = 0x4521;

fn core_set(keys: DisableableKeys) -> DisableKeySet {
    DisableKeySet::from_bits_retain(keys.bits())
}

async fn open(
    channel: &Arc<HidppChannel>,
    index: u8,
) -> Result<Arc<DisableKeysFeature>, WriteError> {
    let mut device = Device::new(Arc::clone(channel), index)
        .await
        .map_err(|_| WriteError::DeviceUnreachable { index })?;
    open_feature::<DisableKeysFeature>(&mut device).await
}

async fn get_disable_keys_info_on_channel(
    channel: &Arc<HidppChannel>,
    index: u8,
) -> Result<DisableKeysInfo, WriteError> {
    let feature = open(channel, index).await?;
    let supported = feature
        .get_capabilities()
        .await
        .map(core_set)
        .map_err(|error| {
            classify_hidpp_error(error, HidppOperation::ReadDisableKeys, FEATURE_ID)
        })?;
    let disabled = feature
        .get_disabled_keys()
        .await
        .map(core_set)
        .map_err(|error| {
            classify_hidpp_error(error, HidppOperation::ReadDisableKeys, FEATURE_ID)
        })?;
    Ok(DisableKeysInfo {
        supported,
        disabled,
    })
}

/// Read Disable Keys capabilities and current state from `route`.
pub async fn get_disable_keys_info(
    backend: &dyn HidBackend,
    route: &DeviceRoute,
) -> Result<DisableKeysInfo, WriteError> {
    let index = route.device_index();
    with_route(backend, route, move |channel| async move {
        get_disable_keys_info_on_channel(&channel, index).await
    })
    .await
}

/// Read Disable Keys capabilities and current state on an already-open channel.
pub async fn get_disable_keys_info_on(
    shared: &SharedChannel,
) -> Result<DisableKeysInfo, WriteError> {
    get_disable_keys_info_on_channel(shared.channel(), shared.device_index()).await
}

async fn set_disabled_keys_on_channel(
    channel: &Arc<HidppChannel>,
    index: u8,
    requested: DisableKeySet,
) -> Result<DisableKeySet, WriteError> {
    let feature = open(channel, index).await?;
    let supported = feature
        .get_capabilities()
        .await
        .map(core_set)
        .map_err(|error| {
            classify_hidpp_error(error, HidppOperation::ReadDisableKeys, FEATURE_ID)
        })?;
    let requested = requested.known();
    if !requested.is_known_subset_of(supported) {
        return Err(WriteError::DisableKeysUnsupported {
            requested,
            supported: supported.known(),
        });
    }

    // Reserved bits are not controls this build can name. Preserve their live
    // state while replacing the complete modeled set.
    let current = feature.get_disabled_keys().await.map_err(|error| {
        classify_hidpp_error(error, HidppOperation::ReadDisableKeys, FEATURE_ID)
    })?;
    let desired_bits = requested.bits() | (current.bits() & !DisableKeySet::KNOWN_MASK);
    let echoed = feature
        .set_disabled_keys(DisableableKeys::from_bits_retain(desired_bits))
        .await
        .map(core_set)
        .map_err(|error| {
            classify_hidpp_error(error, HidppOperation::WriteDisableKeys, FEATURE_ID)
        })?;
    if echoed.known() != requested {
        return Err(WriteError::DisableKeysMismatch {
            expected: requested,
            actual: echoed.known(),
        });
    }
    debug!(index, keys = ?requested, "Disable Keys written");
    Ok(echoed)
}

/// Replace the modeled Disable Keys state on `route`.
pub async fn set_disabled_keys(
    backend: &dyn HidBackend,
    route: &DeviceRoute,
    keys: DisableKeySet,
) -> Result<DisableKeySet, WriteError> {
    let index = route.device_index();
    with_route(backend, route, move |channel| async move {
        set_disabled_keys_on_channel(&channel, index, keys).await
    })
    .await
}

/// Replace the modeled Disable Keys state on an already-open channel.
pub async fn set_disabled_keys_on(
    shared: &SharedChannel,
    keys: DisableKeySet,
) -> Result<DisableKeySet, WriteError> {
    set_disabled_keys_on_channel(shared.channel(), shared.device_index(), keys).await
}
