//! Finds, and on request removes, Alefwall's own objects in the Windows
//! Filtering Platform (WFP). This crate contains no code that adds anything.

pub mod change;
pub mod mark;
pub mod service;

use std::{collections::BTreeMap, ffi::c_void, fmt, ptr::null_mut};

use alefwall_core::PROVIDER_KEY;
use change::OneAtATime;
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree},
    NetworkManagement::WindowsFilteringPlatform::*,
    Security::{Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, SDDL_REVISION_1}, DACL_SECURITY_INFORMATION, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};
use windows::core::{GUID, PWSTR};

const RPC_C_AUTHN_WINNT: u32 = 10;
const TRANSACTION_WAIT_MS: u32 = 15_000;
const PAGE: u32 = 256;
const FWP_E_FILTER_NOT_FOUND: u32 = 0x8032_0003;
const FWP_E_IN_USE: u32 = 0x8032_000A;

pub const OUR_PROVIDER: GUID = GUID::from_u128(PROVIDER_KEY);

/// A failed Windows call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WfpError {
    pub step: &'static str,
    pub code: u32,
}

impl fmt::Display for WfpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} failed (Windows error 0x{:08X})",
            self.step, self.code
        )?;
        match self.code {
            5 => write!(f, ". Administrator approval is needed."),
            1062 | 1753 => write!(
                f,
                ". The Windows \"Base Filtering Engine\" service is not running."
            ),
            _ => Ok(()),
        }
    }
}

fn check(step: &'static str, code: u32) -> Result<(), WfpError> {
    if code == 0 {
        Ok(())
    } else {
        Err(WfpError { step, code })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Filter,
    SubLayer,
    Provider,
}

/// One WFP object. For a provider, `provider` is its own key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub kind: Kind,
    pub key: GUID,
    pub provider: Option<GUID>,
    pub name: String,
}

/// Which objects are kept, by the key of their provider.
type Wanted<'a> = &'a dyn Fn(Option<GUID>) -> bool;

fn is_ours(provider: Option<GUID>) -> bool {
    provider == Some(OUR_PROVIDER)
}

/// Keeps only objects that carry Alefwall's provider key, in the order in which
/// they must be deleted: filters, then sublayers, then the provider.
pub fn ours(all: Vec<Object>) -> Vec<Object> {
    let mut mine: Vec<_> = all
        .into_iter()
        .filter(|o| is_ours(o.provider))
        .collect();
    mine.sort_by_key(|o| o.kind);
    mine
}

#[derive(Debug, Default)]
pub struct Removal {
    pub removed: Vec<Object>,
    /// Sublayers or providers of ours that something else still uses.
    pub in_use: Vec<Object>,
}

pub struct Engine(HANDLE);

impl Drop for Engine {
    fn drop(&mut self) {
        // Closing the session also aborts a transaction that was not committed.
        unsafe { FwpmEngineClose0(self.0) };
    }
}

macro_rules! enumerate {
    ($engine:expr, $template:expr, $step:literal, $create:ident, $next:ident, $destroy:ident, $entry:ident => $body:expr) => {{
        let engine = $engine;
        let mut cursor = HANDLE::default();
        check($step, unsafe { $create(engine, $template, &mut cursor) })?;
        let result = loop {
            let mut entries = null_mut();
            let mut count = 0u32;
            let code = unsafe { $next(engine, cursor, PAGE, &mut entries, &mut count) };
            if code != 0 {
                break Err(WfpError { step: $step, code });
            }
            for i in 0..count as usize {
                // SAFETY: WFP returned `count` valid pointers in `entries`.
                let $entry = unsafe { &**entries.add(i) };
                $body;
            }
            if !entries.is_null() {
                unsafe { FwpmFreeMemory0((&raw mut entries).cast::<*mut c_void>()) };
            }
            if count < PAGE {
                break Ok(());
            }
        };
        unsafe { $destroy(engine, cursor) };
        result?;
    }};
}

impl Engine {
    pub fn open() -> Result<Self, WfpError> {
        let session = FWPM_SESSION0 {
            txnWaitTimeoutInMSec: TRANSACTION_WAIT_MS,
            ..Default::default()
        };
        let mut handle = HANDLE::default();
        check("Opening the Windows filtering engine", unsafe {
            FwpmEngineOpen0(None, RPC_C_AUTHN_WINNT, None, Some(&session), &mut handle)
        })?;
        Ok(Self(handle))
    }

    /// Lists every provider, sublayer and filter that Windows lets us read.
    /// Without administrator rights Windows may leave objects out.
    pub fn list_all(&self) -> Result<Vec<Object>, WfpError> {
        self.list(&|_| true)
    }

    /// Only Alefwall's own. Windows can have many thousands of filters, and here nothing is
    /// kept of the others.
    pub fn list_ours(&self) -> Result<Vec<Object>, WfpError> {
        self.list(&is_ours).map(ours)
    }

    fn list(&self, wanted: Wanted) -> Result<Vec<Object>, WfpError> {
        let mut objects = Vec::new();

        enumerate!(self.0, None, "Listing providers", FwpmProviderCreateEnumHandle0,
        FwpmProviderEnum0, FwpmProviderDestroyEnumHandle0, p => objects.extend(wanted(Some(p.providerKey)).then(|| Object {
            kind: Kind::Provider,
            key: p.providerKey,
            provider: Some(p.providerKey),
            name: text(p.displayData.name),
        })));

        enumerate!(self.0, None, "Listing sublayers", FwpmSubLayerCreateEnumHandle0,
        FwpmSubLayerEnum0, FwpmSubLayerDestroyEnumHandle0, s => {
            let provider = unsafe { s.providerKey.as_ref() }.copied();
            objects.extend(wanted(provider).then(|| Object { kind: Kind::SubLayer, key: s.subLayerKey, provider, name: text(s.displayData.name) }));
        });

        // The plain list leaves out boot-time and disabled filters, so each
        // layer is also asked for those. The map drops duplicates.
        let mut filters = BTreeMap::new();
        enumerate!(self.0, None, "Listing filters", FwpmFilterCreateEnumHandle0,
            FwpmFilterEnum0, FwpmFilterDestroyEnumHandle0, f => add_filter(&mut filters, f, wanted));

        let mut layers = Vec::new();
        enumerate!(self.0, None, "Listing layers", FwpmLayerCreateEnumHandle0,
            FwpmLayerEnum0, FwpmLayerDestroyEnumHandle0, l => layers.push(l.layerKey));
        for layer in layers {
            let template = FWPM_FILTER_ENUM_TEMPLATE0 {
                layerKey: layer,
                enumType: FWP_FILTER_ENUM_FULLY_CONTAINED,
                flags: FWP_FILTER_ENUM_FLAG_INCLUDE_BOOTTIME
                    | FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED,
                actionMask: u32::MAX,
                ..Default::default()
            };
            enumerate!(self.0, Some(&template), "Listing filters in a layer",
                FwpmFilterCreateEnumHandle0, FwpmFilterEnum0, FwpmFilterDestroyEnumHandle0,
                f => add_filter(&mut filters, f, wanted));
        }
        objects.extend(filters.into_values());
        Ok(objects)
    }

    /// Windows' answer to deleting one filter, 0 if it did. Only for tests.
    pub fn delete_filter(&self, key: u128) -> u32 {
        unsafe { FwpmFilterDeleteByKey0(self.0, &GUID::from_u128(key)) }
    }

    /// Who may touch this object, in Windows' own short writing. Only for tests.
    pub fn rights(&self, object: &Object) -> Result<String, WfpError> {
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let (mut owner, mut group, mut list, mut audit) = (PSID::default(), PSID::default(), null_mut(), null_mut());
        let (mut all, mut said) = (PSECURITY_DESCRIPTOR::default(), PWSTR::null());
        // SAFETY: Windows makes both, and gets both back after the text was copied.
        unsafe {
            let ask = match object.kind {
                Kind::Filter => FwpmFilterGetSecurityInfoByKey0,
                Kind::SubLayer => FwpmSubLayerGetSecurityInfoByKey0,
                Kind::Provider => FwpmProviderGetSecurityInfoByKey0,
            };
            check("Reading the rights", ask(self.0, Some(&object.key), what.0, &mut owner, &mut group, &mut list, &mut audit, &mut all))?;
            let done = ConvertSecurityDescriptorToStringSecurityDescriptorW(all, SDDL_REVISION_1, what, &mut said, None);
            let words = text(said);
            LocalFree(Some(HLOCAL(said.0.cast())));
            FwpmFreeMemory0((&raw mut all.0).cast());
            done.map(|()| words).map_err(|e| WfpError { step: "Reading the rights", code: e.code().0 as u32 })
        }
    }

    /// Deletes Alefwall's objects in one transaction. On an error nothing is
    /// changed: a change that isn't finished cancels itself.
    pub fn remove_ours(&self) -> Result<Removal, WfpError> {
        let one = OneAtATime::new(self.0);
        let failed = |step| move |code| WfpError { step, code };
        let change = one.begin().map_err(failed("Starting the change"))?;
        let outcome = self.delete_ours()?;
        change.finish().map_err(failed("Saving the change"))?;
        Ok(outcome)
    }

    fn delete_ours(&self) -> Result<Removal, WfpError> {
        let mut outcome = Removal::default();
        for object in ours(self.list_all()?) {
            let (step, code) = unsafe {
                match object.kind {
                    Kind::Filter => (
                        "Removing a filter",
                        FwpmFilterDeleteByKey0(self.0, &object.key),
                    ),
                    Kind::SubLayer => (
                        "Removing a sublayer",
                        FwpmSubLayerDeleteByKey0(self.0, &object.key),
                    ),
                    Kind::Provider => (
                        "Removing the provider",
                        FwpmProviderDeleteByKey0(self.0, &object.key),
                    ),
                }
            };
            match code {
                0 => outcome.removed.push(object),
                FWP_E_FILTER_NOT_FOUND if object.kind == Kind::Filter => {}
                // Only filters can block traffic, so an occupied container must
                // not stop our filters from being removed.
                FWP_E_IN_USE if object.kind != Kind::Filter => outcome.in_use.push(object),
                _ => return Err(WfpError { step, code }),
            }
        }
        Ok(outcome)
    }
}

fn add_filter(filters: &mut BTreeMap<u128, Object>, f: &FWPM_FILTER0, wanted: Wanted) {
    let provider = unsafe { f.providerKey.as_ref() }.copied();
    if !wanted(provider) {
        return;
    }
    filters
        .entry(f.filterKey.to_u128())
        .or_insert_with(|| Object {
            kind: Kind::Filter,
            key: f.filterKey,
            provider,
            name: text(f.displayData.name),
        });
}

fn text(value: PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    // SAFETY: WFP strings are null-terminated.
    String::from_utf16_lossy(unsafe { value.as_wide() })
}

/// Whether this process has administrator rights.
pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let read = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        let _ = CloseHandle(token);
        read.is_ok() && elevation.TokenIsElevated != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(kind: Kind, key: u128, provider: Option<GUID>) -> Object {
        Object {
            kind,
            key: GUID::from_u128(key),
            provider,
            name: String::new(),
        }
    }

    #[test]
    fn nothing_present_selects_nothing() {
        assert!(ours(Vec::new()).is_empty());
    }

    #[test]
    fn objects_of_others_are_never_selected() {
        let other = GUID::from_u128(PROVIDER_KEY ^ 1);
        let all = vec![
            object(Kind::Filter, 1, None),
            object(Kind::Filter, 2, Some(other)),
            object(Kind::SubLayer, 3, None),
            // Our sublayer key alone is not enough: the provider must match.
            object(Kind::SubLayer, alefwall_core::SUBLAYER_KEY, Some(other)),
            object(Kind::Provider, PROVIDER_KEY ^ 1, Some(other)),
        ];
        assert!(ours(all).is_empty());
    }

    #[test]
    fn nothing_is_kept_of_the_filters_of_others() {
        let (mut mine, mut others) = (OUR_PROVIDER, GUID::from_u128(PROVIDER_KEY ^ 1));
        let filter = |key, provider: *mut GUID| FWPM_FILTER0 { filterKey: GUID::from_u128(key), providerKey: provider, ..Default::default() };
        let all = [filter(1, null_mut()), filter(2, &mut others), filter(3, &mut mine), filter(3, &mut mine), filter(4, &mut mine)];
        let kept = |wanted: Wanted| {
            let mut filters = BTreeMap::new();
            all.iter().for_each(|f| add_filter(&mut filters, f, wanted));
            filters.into_keys().collect::<Vec<_>>()
        };
        assert_eq!((kept(&is_ours), kept(&|_| true)), (vec![3, 4], vec![1, 2, 3, 4]));
    }

    #[test]
    fn our_objects_are_selected_in_delete_order() {
        let all = vec![
            object(Kind::Provider, PROVIDER_KEY, Some(OUR_PROVIDER)),
            object(Kind::SubLayer, 2, Some(OUR_PROVIDER)),
            object(Kind::Filter, 9, None),
            object(Kind::Filter, 1, Some(OUR_PROVIDER)),
        ];
        let kinds: Vec<_> = ours(all).iter().map(|o| o.kind).collect();
        assert_eq!(kinds, [Kind::Filter, Kind::SubLayer, Kind::Provider]);
    }
}
