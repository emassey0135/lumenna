//! What screen readers are told beyond what the stock controls report, through Dynamic
//! Annotation (`IAccPropServices`) — Microsoft's way of adding to a standard control's
//! accessibility without writing a provider for it, which is the whole point of using stock
//! controls.
//!
//! Two things only: a control's name, where no label beside it gives one; and the status
//! line as a live region, which is how a change is announced: a screen reader does not
//! notice a change it did not cause by moving focus. The live region is the documented Win32
//! route — `LiveSetting` on the control, then `EVENT_OBJECT_LIVEREGIONCHANGED` — which NVDA,
//! JAWS and Narrator all read.

use std::cell::OnceCell;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::Win32::UI::Accessibility::{
    CLSID_AccPropServices, HeadingLevel_Property_GUID, HeadingLevel1, HelpText_Property_GUID, IAccPropServices, LiveSetting_Property_GUID,
    Name_Property_GUID, NotifyWinEvent, PROPID_ACC_DESCRIPTION, PROPID_ACC_NAME,
};
use windows::Win32::UI::WindowsAndMessaging::{CHILDID_SELF, EVENT_OBJECT_LIVEREGIONCHANGED, OBJID_CLIENT};
use windows::core::HSTRING;

/// UI Automation's `Polite`: said after what the screen reader is saying now — the row focus
/// has just moved to — rather than cutting it off.
const POLITE: i32 = 1;

thread_local! {
    static SERVICES: OnceCell<Option<IAccPropServices>> = const { OnceCell::new() };
}

fn with_services(act: impl FnOnce(&IAccPropServices)) {
    SERVICES.with(|cell| {
        let services = cell.get_or_init(|| unsafe {
            CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER).ok()
        });
        if let Some(services) = services {
            act(services);
        }
    });
}

/// Names a control: what a screen reader calls it.
pub fn set_name(hwnd: HWND, name: &str) {
    with_services(|services| unsafe {
        let _ = services.SetHwndPropStr(
            hwnd,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            PROPID_ACC_NAME,
            &HSTRING::from(name),
        );
    });
}

/// Names one part of a stock control (its MSAA child id), such as a date picker's button, which
/// the control leaves unnamed: as MSAA's name and as UI Automation's, which Windows' proxy for a
/// part does not carry over.
pub fn set_item_name(hwnd: HWND, item: u32, name: &str) {
    with_services(|services| unsafe {
        let text = HSTRING::from(name);
        let _ = services.SetHwndPropStr(hwnd, OBJID_CLIENT.0 as u32, item, PROPID_ACC_NAME, &text);
        let _ = services.SetHwndPropStr(hwnd, OBJID_CLIENT.0 as u32, item, Name_Property_GUID, &text);
    });
}

/// Describes a control: what a screen reader says after its name and role, such as what a
/// field takes. The Mac's hints, in Windows' terms.
pub fn set_description(hwnd: HWND, description: &str) {
    with_services(|services| unsafe {
        let _ = services.SetHwndPropStr(
            hwnd,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            PROPID_ACC_DESCRIPTION,
            &HSTRING::from(description),
        );
    });
}

/// Describes one item of a list box or tree view (its MSAA child id; a list box's first is 1):
/// why a choice is offered, said after it, never as part of its name. Both MSAA's description,
/// which NVDA and JAWS read from these controls, and UI Automation's help text: Windows' own
/// UI Automation proxy for an item does not carry an annotated description over to it.
pub fn set_item_description(hwnd: HWND, item: u32, description: &str) {
    with_services(|services| unsafe {
        let text = HSTRING::from(description);
        let _ = services.SetHwndPropStr(hwnd, OBJID_CLIENT.0 as u32, item, PROPID_ACC_DESCRIPTION, &text);
        let _ = services.SetHwndPropStr(hwnd, OBJID_CLIENT.0 as u32, item, HelpText_Property_GUID, &text);
    });
}

/// Marks one item of a tree view (its MSAA child id) a heading of `level` (1 to 9), or no
/// heading with `None`: UI Automation's heading level, which Narrator says and moves by. Its role
/// stays the tree's item, so its level, position and folding are still the tree's to report:
/// MSAA has no heading level beside a role, and a heading's role would lose them.
pub fn set_item_heading(hwnd: HWND, item: u32, level: Option<u32>) {
    with_services(|services| unsafe {
        match level {
            Some(level) => {
                let level = HeadingLevel1.0 + i32::try_from(level.clamp(1, 9) - 1).unwrap_or(0);
                let _ = services.SetHwndProp(hwnd, OBJID_CLIENT.0 as u32, item, HeadingLevel_Property_GUID, &integer(level));
            }
            None => {
                let _ = services.ClearHwndProps(hwnd, OBJID_CLIENT.0 as u32, item, &[HeadingLevel_Property_GUID]);
            }
        }
    });
}

/// A whole number as a property's value.
fn integer(value: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                Anonymous: VARIANT_0_0_0 { lVal: value },
                ..Default::default()
            }),
        },
    }
}

/// Makes a static control a polite live region: whenever [`changed`] is called, its text is
/// read out.
pub fn make_live(hwnd: HWND) {
    let value = integer(POLITE);
    with_services(|services| unsafe {
        let _ = services.SetHwndProp(hwnd, OBJID_CLIENT.0 as u32, CHILDID_SELF, LiveSetting_Property_GUID, &value);
    });
}

/// Says that a live region's text changed, so it is read.
pub fn changed(hwnd: HWND) {
    unsafe { NotifyWinEvent(EVENT_OBJECT_LIVEREGIONCHANGED, hwnd, OBJID_CLIENT.0, CHILDID_SELF as i32) };
}

/// Lets go of what was set on a control, before it is destroyed.
pub fn clear(hwnd: HWND) {
    with_services(|services| unsafe {
        let _ = services.ClearHwndProps(
            hwnd,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            &[PROPID_ACC_NAME, PROPID_ACC_DESCRIPTION, LiveSetting_Property_GUID],
        );
    });
}
