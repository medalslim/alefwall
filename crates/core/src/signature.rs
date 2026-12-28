//! Checks a program file's signature on this PC only. Nothing is looked up online:
//! revocation uses what Windows already has stored.

use std::{
    ffi::c_void,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    sync::Arc,
};

use windows::{
    Win32::{
        Foundation::{
            CERT_E_REVOCATION_FAILURE, CRYPT_E_NO_REVOCATION_CHECK, CRYPT_E_REVOCATION_OFFLINE, FILETIME,
            HANDLE, HWND, TRUST_E_NOSIGNATURE, TRUST_E_PROVIDER_UNKNOWN,
            TRUST_E_SUBJECT_FORM_UNKNOWN,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo,
            GetFileInformationByHandle, GetFileInformationByHandleEx,
        },
        Security::{
            Cryptography::{CERT_CONTEXT, CERT_NAME_ISSUER_FLAG, CERT_NAME_SIMPLE_DISPLAY_TYPE, Catalog::*, CertGetNameStringW},
            WinTrust::*,
        },
    },
    core::{HRESULT, PCWSTR, w},
};

use crate::{exact, verified::Signature};

/// Which file this is, and which state of it. An answer about a file counts only for as long
/// as this stays the same, because another file can take its place under the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    volume: u32,
    file: u64,
    size: u64,
    written: i64,
    changed: i64,
    created: i64,
}

/// Who stands behind a valid signature, from the very check that found it valid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paper {
    pub issuer: String,
    /// When it was signed, in Windows' own counting. Only if somebody else confirmed the time.
    pub signed: Option<i64>,
    /// When the signer's certificate runs out. The signature outlives it if the time is confirmed.
    pub until: i64,
    /// The signature is on one of Windows' lists of files, and not in the file itself.
    pub listed: bool,
    /// The certificates, from the signer's own upward, without the last one.
    pub chain: Vec<Arc<[u8]>>,
}

impl Stamp {
    /// Reads nothing from inside the file. None if it isn't there.
    pub fn of(path: &Path) -> Option<Self> {
        Self::of_open(&exact::open_for(path, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)?)
    }

    pub fn of_open(file: &std::fs::File) -> Option<Self> {
        let handle = HANDLE(file.as_raw_handle());
        let (mut about, mut times) = (BY_HANDLE_FILE_INFORMATION::default(), FILE_BASIC_INFO::default());
        // SAFETY: both buffers are of the kind and size that Windows is told.
        unsafe {
            GetFileInformationByHandle(handle, &mut about).ok()?;
            let size = size_of::<FILE_BASIC_INFO>() as u32;
            GetFileInformationByHandleEx(handle, FileBasicInfo, (&raw mut times).cast(), size).ok()?;
        }
        let whole = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
        Some(Self {
            volume: about.dwVolumeSerialNumber,
            file: whole(about.nFileIndexHigh, about.nFileIndexLow),
            size: whole(about.nFileSizeHigh, about.nFileSizeLow),
            written: times.LastWriteTime,
            changed: times.ChangeTime,
            created: times.CreationTime,
        })
    }
}

impl Stamp {
    /// The same file, in whatever state.
    pub fn same_file(&self, other: &Self) -> bool {
        (self.volume, self.file) == (other.volume, other.file)
    }

    /// Whether it came here, was renamed or was written after this moment, in Windows' own
    /// counting. A no proves nothing: copies keep some of the old times, others can be set, and
    /// a whole folder can be renamed.
    pub fn changed_after(&self, moment: i64) -> bool {
        self.changed > moment || self.created > moment
    }
}

/// Reads the whole file, so call it away from the window's own thread.
pub fn check(path: &Path) -> Signature {
    check_fully(path).0
}

/// The same, with the certificate behind a valid signature.
pub fn check_fully(path: &Path) -> (Signature, Option<Paper>) {
    // Only what is read through this handle counts. The path is for messages.
    let Some(file) = exact::open(path) else {
        return (Signature::Unknown, None);
    };
    let name = wide(path.as_os_str());
    let handle = HANDLE(file.as_raw_handle());

    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(name.as_ptr()),
        hFile: handle,
        ..Default::default()
    };
    let subject = WINTRUST_DATA_0 { pFile: &mut info };
    match verify(WTD_CHOICE_FILE, subject) {
        // Most of Windows' own files are signed in a separate catalogue instead.
        (Signature::None, _) => in_catalogue(handle, &name),
        found => found,
    }
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn verify(choice: WINTRUST_DATA_UNION_CHOICE, subject: WINTRUST_DATA_0) -> (Signature, Option<Paper>) {
    let (result, found) = ask_windows(choice, subject, true);
    let unknown = [
        CERT_E_REVOCATION_FAILURE,
        CRYPT_E_REVOCATION_OFFLINE,
        CRYPT_E_NO_REVOCATION_CHECK,
    ];
    let (result, found) = if unknown.contains(&result) {
        // Nothing stored about revocation: check everything else.
        ask_windows(choice, subject, false)
    } else {
        (result, found)
    };
    match (result, found) {
        (HRESULT(0), Some((publisher, paper))) => (Signature::Valid(publisher), Some(paper)),
        (TRUST_E_NOSIGNATURE | TRUST_E_SUBJECT_FORM_UNKNOWN | TRUST_E_PROVIDER_UNKNOWN, _) => {
            (Signature::None, None)
        }
        _ => (Signature::Bad, None),
    }
}

fn ask_windows(
    choice: WINTRUST_DATA_UNION_CHOICE,
    subject: WINTRUST_DATA_0,
    revocation: bool,
) -> (HRESULT, Option<(String, Paper)>) {
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: if revocation {
            WTD_REVOKE_WHOLECHAIN
        } else {
            WTD_REVOKE_NONE
        },
        dwUnionChoice: choice,
        Anonymous: subject,
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL
            | if revocation {
                WTD_REVOCATION_CHECK_CHAIN
            } else {
                WTD_REVOCATION_CHECK_NONE
            },
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: every pointer in `data` outlives both calls, and the second call
    // frees what the first one allocated.
    unsafe {
        let data = &raw mut data;
        let pointer = data.cast::<c_void>();
        let result = HRESULT(WinVerifyTrust(HWND::default(), &mut action, pointer));
        let found = result.is_ok().then(|| signer((*data).hWVTStateData)).flatten();
        (*data).dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND::default(), &mut action, pointer);
        (result, found)
    }
}

/// # Safety
/// The certificate must be a valid one.
unsafe fn name_of(certificate: *const CERT_CONTEXT, flags: u32) -> Option<String> {
    let mut name = [0u16; 256];
    // SAFETY: the caller's promise, and Windows knows how long the buffer is.
    let length = unsafe { CertGetNameStringW(certificate, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, None, Some(&mut name)) } as usize;
    (length > 1).then(|| String::from_utf16_lossy(&name[..length - 1]))
}

/// # Safety
/// It must be the state of a check that wasn't closed yet.
unsafe fn signer(state: HANDLE) -> Option<(String, Paper)> {
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        let certificate = WTHelperGetProvCertFromChain(signer, 0).as_ref()?.pCert;
        let publisher = name_of(certificate, 0)?;
        let about = signer.as_ref()?;
        let confirmed = about.csCounterSigners > 0 && about.pasCounterSigners.as_ref().is_some_and(|other| other.dwError == 0);
        let time = |time: FILETIME| i64::from(time.dwHighDateTime) << 32 | i64::from(time.dwLowDateTime);
        let until = (*certificate).pCertInfo.as_ref().map_or(0, |info| time(info.NotAfter));
        let one = |at| {
            let one = WTHelperGetProvCertFromChain(signer, at).as_ref()?;
            let certificate = one.pCert.as_ref()?;
            // The last one is Windows' own copy, so there is no need to carry it along.
            let whole = !one.fSelfSigned.as_bool() && !certificate.pbCertEncoded.is_null();
            whole.then(|| Arc::from(std::slice::from_raw_parts(certificate.pbCertEncoded, certificate.cbCertEncoded as usize)))
        };
        let chain = (0..about.csCertChain.min(MOST_IN_CHAIN)).map_while(one).collect();
        Some((publisher, Paper { issuer: name_of(certificate, CERT_NAME_ISSUER_FLAG).unwrap_or_default(), signed: confirmed.then(|| time(about.sftVerifyAsOf)), until, listed: false, chain }))
    }
}

pub const MOST_IN_CHAIN: u32 = 5;

fn in_catalogue(file: HANDLE, name: &[u16]) -> (Signature, Option<Paper>) {
    let mut admin = 0isize;
    // SAFETY: the buffers outlive the calls, and both contexts are released.
    unsafe {
        if CryptCATAdminAcquireContext2(&mut admin, None, w!("SHA256"), None, None).is_err() {
            return (Signature::Unknown, None);
        }
        let mut hash = [0u8; 32];
        let mut length = hash.len() as u32;
        let hashed = CryptCATAdminCalcHashFromFileHandle2(
            admin,
            file,
            &mut length,
            Some(hash.as_mut_ptr()),
            None,
        );
        let catalogue = if hashed.is_ok() {
            CryptCATAdminEnumCatalogFromHash(admin, &hash, None, None)
        } else {
            0
        };
        let mut found = (Signature::None, None);
        if catalogue != 0 {
            let mut info = CATALOG_INFO {
                cbStruct: size_of::<CATALOG_INFO>() as u32,
                ..Default::default()
            };
            if CryptCATCatalogInfoFromContext(catalogue, &mut info, 0).is_ok() {
                // The file's place in the catalogue is its hash written as text.
                let tag: String = hash.iter().map(|byte| format!("{byte:02X}")).collect();
                let tag = wide(tag.as_ref());
                let mut subject = WINTRUST_CATALOG_INFO {
                    cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
                    pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
                    pcwszMemberTag: PCWSTR(tag.as_ptr()),
                    pcwszMemberFilePath: PCWSTR(name.as_ptr()),
                    hMemberFile: file,
                    pbCalculatedFileHash: hash.as_mut_ptr(),
                    cbCalculatedFileHash: length,
                    hCatAdmin: admin,
                    ..Default::default()
                };
                let subject = WINTRUST_DATA_0 {
                    pCatalog: &mut subject,
                };
                found = verify(WTD_CHOICE_CATALOG, subject);
            }
            let _ = CryptCATAdminReleaseCatalogContext(admin, catalogue, 0);
        }
        let _ = CryptCATAdminReleaseContext(admin, 0);
        (found.0, found.1.map(|paper| Paper { listed: true, ..paper }))
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf};

    use super::*;

    fn windows_file(name: &str) -> PathBuf {
        PathBuf::from(env::var_os("SystemRoot").unwrap()).join(name)
    }

    #[test]
    fn the_paper_belongs_to_the_signature() {
        let (signature, paper) = check_fully(&windows_file("explorer.exe"));
        let paper = paper.unwrap();
        assert!(matches!(signature, Signature::Valid(_)) && paper.issuer.starts_with("Microsoft"), "{}", paper.issuer);
        // Certificates begin like this, and the last one is left out.
        assert!((1..=MOST_IN_CHAIN as usize).contains(&paper.chain.len()) && paper.chain.iter().all(|one| one[0] == 0x30));
        assert!(paper.signed.is_none_or(|signed| signed < paper.until));
        assert!(check_fully(&windows_file("notepad.exe")).1.is_some());
        assert_eq!(check_fully(&env::current_exe().unwrap()), (Signature::None, None));
    }

    #[test]
    fn windows_files_are_valid() {
        for name in [
            "explorer.exe",
            "System32\\svchost.exe",
            "System32\\notepad.exe",
        ] {
            let Signature::Valid(publisher) = check(&windows_file(name)) else {
                panic!("{name}")
            };
            assert!(publisher.starts_with("Microsoft"), "{name}: {publisher}");
        }
    }

    #[test]
    fn another_file_under_the_same_name_is_noticed() {
        let folder = env::temp_dir().join(format!("alefwall-stamp-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (file, other) = (folder.join("a.exe"), folder.join("b.exe"));
        assert_eq!(Stamp::of(&file), None);
        fs::write(&file, "one").unwrap();
        fs::write(&other, "two").unwrap();
        let first = Stamp::of(&file).unwrap();
        assert_eq!(Stamp::of(&file), Some(first));
        // Another file with the same length and the same times.
        let times = file.metadata().unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(&other).unwrap().set_modified(times).unwrap();
        fs::rename(&other, &file).unwrap();
        let second = Stamp::of(&file).unwrap();
        assert_ne!(second, first);
        // The same file with something else in it, and its time set back.
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(&file, "six").unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(times).unwrap();
        assert_ne!(Stamp::of(&file), Some(second));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn changed_unsigned_and_missing_files_are_not() {
        let copy = env::temp_dir().join(format!("alefwall-signature-{}.exe", std::process::id()));
        let mut bytes = fs::read(windows_file("explorer.exe")).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        fs::write(&copy, bytes).unwrap();
        let changed = check(&copy);
        fs::remove_file(copy).unwrap();
        assert!(!matches!(changed, Signature::Valid(_)), "{changed:?}");

        assert_eq!(check(&env::current_exe().unwrap()), Signature::None);
        assert_eq!(check(Path::new("C:\\no\\such\\file.exe")), Signature::Unknown);
    }
}
