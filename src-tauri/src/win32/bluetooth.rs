//! « Bluetooth … » list (Start menu quick settings, Quick Toggles flyout): paired Bluetooth Classic and LE devices with
//! their connection state and kind, then the unpaired ones Windows sees nearby, from WinRT association-endpoint
//! queries (no per-device round trip). A nearby device can be paired from Lucent (`pair`, no-PIN pairing; one that
//! needs a PIN fails and the UI opens Windows' page). Windows has no public API to connect / disconnect a paired
//! device for another app: a click opens Windows' Bluetooth page. Battery levels are not exposed by a documented endpoint property, so none is shown.

use serde::Serialize;
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows_collections::{IIterable, IMapView};
use windows::Foundation::IReference;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{HSTRING, IInspectable, Interface};

/// Bluetooth Classic and Bluetooth LE association-endpoint protocols; `paired` picks paired or nearby unpaired.
fn aqs(paired: bool) -> String {
    format!(
        "(System.Devices.Aep.ProtocolId:=\"{{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}}\" OR System.Devices.Aep.ProtocolId:=\"{{bb7bb05e-5972-42b5-94fc-76eaa7084d49}}\") AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#{}",
        if paired { "True" } else { "False" }
    )
}
const IS_CONNECTED: &str = "System.Devices.Aep.IsConnected";
const COD_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const LE_CATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Category";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BtDevice {
    pub id: String,
    pub name: String,
    /// "audio" | "mouse" | "keyboard" | "phone" | "controller" | "computer" | "other".
    pub kind: &'static str,
    pub connected: bool,
    /// false = seen nearby, not paired yet.
    pub paired: bool,
}

/// Bluetooth Classic major device class (Cod bits 8..12) + LE appearance category -> icon kind; the
/// name separates keyboards / mice / gamepads, which share the peripheral class.
pub fn kind_of(cod_major: Option<u16>, le_category: Option<u16>, name: &str) -> &'static str {
    let lower = name.to_lowercase();
    let named = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    match (cod_major, le_category) {
        (Some(4), _) => "audio",
        (Some(2), _) => "phone",
        (Some(1), _) => "computer",
        (Some(5), _) if named(&["keyboard", "clavier", "keys"]) => "keyboard",
        (Some(5), _) if named(&["controller", "gamepad", "manette", "xbox", "dualsense", "dualshock", "joy"]) => "controller",
        (Some(5), _) => "mouse",
        // LE appearance categories (Bluetooth Assigned Numbers): 15 HID, 1 phone, 2 computer, 33 audio sink, 37 earbud…
        (_, Some(15)) if named(&["keyboard", "clavier", "keys"]) => "keyboard",
        (_, Some(15)) if named(&["controller", "gamepad", "manette", "xbox"]) => "controller",
        (_, Some(15)) => "mouse",
        (_, Some(1)) => "phone",
        (_, Some(2)) => "computer",
        (_, Some(33..=37)) => "audio",
        _ if named(&["buds", "airpods", "headphone", "headset", "casque", "speaker", "enceinte", "earbuds", "wh-", "wf-"]) => "audio",
        _ if named(&["controller", "gamepad", "manette", "xbox", "dualsense"]) => "controller",
        _ => "other",
    }
}

fn prop<T: windows::core::RuntimeType + 'static>(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<T> {
    let value = map.Lookup(&HSTRING::from(key)).ok()?;
    value.cast::<IReference<T>>().ok()?.Value().ok()
}

/// Paired devices (connected first, then by name), then nearby unpaired ones by name. COM (MTA) is initialised on
/// the calling thread.
pub fn devices() -> Result<Vec<BtDevice>, String> {
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let out = (|| -> windows::core::Result<Vec<BtDevice>> {
        let props = IIterable::<HSTRING>::from(vec![HSTRING::from(IS_CONNECTED), HSTRING::from(COD_MAJOR), HSTRING::from(LE_CATEGORY)]);
        let mut out = Vec::new();
        for paired in [true, false] {
            let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&HSTRING::from(aqs(paired)), &props, DeviceInformationKind::AssociationEndpoint)?.join()?;
            for info in found {
                let name = info.Name()?.to_string();
                if name.is_empty() {
                    continue;
                }
                let map = info.Properties()?;
                let connected = paired && prop::<bool>(&map, IS_CONNECTED).unwrap_or(false);
                let cod = prop::<u16>(&map, COD_MAJOR);
                let le = prop::<u16>(&map, LE_CATEGORY);
                out.push(BtDevice { id: info.Id()?.to_string(), kind: kind_of(cod, le, &name), name, connected, paired });
            }
        }
        // The same headset is often paired twice (Classic + LE): keep one row per name, connected wins.
        out.sort_by(|a, b| b.paired.cmp(&a.paired).then(b.connected.cmp(&a.connected)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        out.dedup_by(|b, a| a.name.eq_ignore_ascii_case(&b.name));
        Ok(out)
    })()
    .map_err(|e| e.message().to_string());
    if init {
        unsafe { CoUninitialize() };
    }
    out
}

/// Pairs a nearby device (no-PIN pairing). `Err("pin")` when it needs a PIN or a confirmation Lucent cannot show:
/// the UI then opens Windows' Bluetooth page.
pub fn pair(id: &str) -> Result<(), String> {
    use windows::Devices::Enumeration::DevicePairingResultStatus as S;
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let out = (|| -> windows::core::Result<S> {
        let info = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))?.join()?;
        info.Pairing()?.PairAsync()?.join()?.Status()
    })();
    if init {
        unsafe { CoUninitialize() };
    }
    match out.map_err(|e| e.message().to_string())? {
        S::Paired | S::AlreadyPaired => Ok(()),
        S::AuthenticationFailure | S::AuthenticationNotAllowed | S::RejectedByHandler | S::PairingCanceled | S::NoSupportedProfiles => Err("pin".into()),
        other => Err(format!("pairing failed ({})", other.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::kind_of;

    #[test]
    fn device_classes_map_to_icons() {
        assert_eq!(kind_of(Some(4), None, "WH-1000XM4"), "audio");
        assert_eq!(kind_of(Some(5), None, "MX Keys"), "keyboard");
        assert_eq!(kind_of(Some(5), None, "MX Master 3"), "mouse");
        assert_eq!(kind_of(Some(5), None, "Xbox Wireless Controller"), "controller");
        assert_eq!(kind_of(Some(2), None, "Pixel 8"), "phone");
        assert_eq!(kind_of(None, Some(15), "Logi POP Keys"), "keyboard");
        assert_eq!(kind_of(None, Some(15), "Pebble M350"), "mouse");
        assert_eq!(kind_of(None, None, "Galaxy Buds2"), "audio");
        assert_eq!(kind_of(None, None, "Thermostat"), "other");
    }
}
