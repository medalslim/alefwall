//! Opens Windows' own certificate window, or the folder of a file. Both only after a click,
//! and in a copy of Alefwall that ends right afterwards, because Windows loads much for them.

use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

use alefwall_core::signature::Paper;

/// Starts the copy that shows one of them. What to show comes on its input.
pub const SHOW: &str = "--show";

/// None if it couldn't be started.
pub fn certificate(paper: &Paper) -> Option<()> {
    start(&format!("certificate\n{}", lines(paper)))
}

fn lines(paper: &Paper) -> String {
    let one = |bytes: &std::sync::Arc<[u8]>| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    paper.chain.iter().map(one).collect::<Vec<_>>().join("\n")
}

/// The same, in this program.
#[cfg(feature = "trial")]
pub fn certificate_now(paper: &Paper) {
    show_certificate(&lines(paper));
}

pub fn folder(path: &str) -> Option<()> {
    start(&format!("folder\n{path}"))
}

fn start(what: &str) -> Option<()> {
    let mut copy = Command::new(std::env::current_exe().ok()?);
    // Not a console window for a moment.
    let mut copy = copy.arg(SHOW).creation_flags(0x0800_0000).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
    copy.stdin.take()?.write_all(what.as_bytes()).ok()
}

/// What the copy does.
pub fn run() {
    let mut what = String::new();
    let _ = std::io::stdin().take(512 * 1024).read_to_string(&mut what);
    match what.split_once('\n') {
        Some(("certificate", chain)) => _ = show_certificate(chain),
        Some(("folder", path)) => _ = show_folder(path),
        _ => {}
    }
}

fn show_certificate(chain: &str) -> Option<()> {
    use windows::{
        Win32::{
            Security::Cryptography::{
                CERT_OPEN_STORE_FLAGS, CERT_STORE_ADD_ALWAYS, CERT_STORE_PROV_MEMORY, CertAddEncodedCertificateToStore, CertCloseStore, CertCreateCertificateContext,
                CertFreeCertificateContext, CertOpenStore, UI::*, X509_ASN_ENCODING,
            },
            System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
        core::{BOOL, s, w},
    };
    type Show = unsafe extern "system" fn(*const CRYPTUI_VIEWCERTIFICATE_STRUCTW, *mut BOOL) -> BOOL;
    let chain: Vec<_> = chain.lines().map_while(crate::live::certificate).collect();
    // SAFETY: the function has this form, and all that is pointed to lives until its window is
    // closed. The store and the certificate are given back once.
    unsafe {
        let library = LoadLibraryExW(w!("cryptui.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let show: Show = std::mem::transmute(GetProcAddress(library, s!("CryptUIDlgViewCertificateW"))?);
        let certificate = CertCreateCertificateContext(X509_ASN_ENCODING, chain.first()?);
        if certificate.is_null() {
            return None;
        }
        // The others come along, so that Windows need not look for them.
        let mut store = CertOpenStore(CERT_STORE_PROV_MEMORY, Default::default(), None, CERT_OPEN_STORE_FLAGS(0), None).ok()?;
        for other in &chain[1..] {
            let _ = CertAddEncodedCertificateToStore(Some(store), X509_ASN_ENCODING, other, CERT_STORE_ADD_ALWAYS, None);
        }
        let about = CRYPTUI_VIEWCERTIFICATE_STRUCTW {
            dwSize: size_of::<CRYPTUI_VIEWCERTIFICATE_STRUCTW>() as u32,
            // Only to look at: nothing to install or to change, no links, and only from what
            // this PC has already.
            dwFlags: CRYPTUI_DISABLE_ADDTOSTORE | CRYPTUI_DISABLE_EDITPROPERTIES | CRYPTUI_DISABLE_HTMLLINK | CRYPTUI_DISABLE_ISSUERSTATEMENT | CRYPTUI_CACHE_ONLY_URL_RETRIEVAL,
            szTitle: w!("Certificate"),
            pCertContext: certificate,
            cStores: 1,
            rghStores: &mut store,
            ..Default::default()
        };
        let _ = show(&about, &mut BOOL(0));
        let _ = CertCloseStore(Some(store), 0);
        let _ = CertFreeCertificateContext(Some(certificate));
    }
    Some(())
}

/// Explorer, with the file selected. The path is never run or read as a command.
#[cfg(not(any(test, feature = "trial")))]
fn show_folder(path: &str) -> Option<()> {
    use windows::{
        Win32::{
            System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
            UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems},
        },
        core::HSTRING,
    };
    if !alefwall_core::exact::is_exact(path.as_ref()) {
        return None;
    }
    // SAFETY: the list is made and given back here, on a thread that is ready for it.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().ok()?;
        let item = ILCreateFromPathW(&HSTRING::from(path));
        let shown = !item.is_null() && SHOpenFolderAndSelectItems(item, None, 0).is_ok();
        ILFree(Some(item));
        CoUninitialize();
        shown.then_some(())
    }
}

/// Tests never open Explorer.
#[cfg(any(test, feature = "trial"))]
fn show_folder(path: &str) -> Option<()> {
    alefwall_core::exact::is_exact(path.as_ref()).then_some(())
}
