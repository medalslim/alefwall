//! alefwall-service.exe: watches which programs use the internet and how much, and keeps a
//! history for each person. It can't allow, block or change anything on the network.
#![windows_subsystem = "windows"]

use std::{
    process::ExitCode,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use alefwall_counter::modest;
use alefwall_service::who::Team;
use books::Books;
use watch::Order;

mod books;
#[cfg(not(feature = "trial"))]
mod events;
#[cfg(feature = "trial")]
#[path = "made_up.rs"]
mod events;
#[cfg_attr(feature = "trial", allow(dead_code))]
mod heard;
mod install;
mod people;
mod server;
mod watch;
#[cfg(not(feature = "trial"))]
mod windows_service;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--install"] => ExitCode::from(install::install()),
        ["--remove"] => ExitCode::from(install::remove(false)),
        ["--remove", "--with-history"] => ExitCode::from(install::remove(true)),
        #[cfg(feature = "trial")]
        ["--practice", folder, pipe] => practice(folder.into(), pipe.into()),
        #[cfg(not(feature = "trial"))]
        [] => {
            modest::give_up_what_is_not_needed();
            if windows_service::dispatch() { ExitCode::SUCCESS } else { ExitCode::from(2) }
        }
        _ => ExitCode::from(2),
    }
}

/// A fault anywhere ends all of it, and Windows starts it again. Half a service would look as
/// if nothing happened on the network.
fn end_with_any_fault() {
    std::panic::set_hook(Box::new(|_| std::process::exit(70)));
}

/// Watches and answers until it is told to stop.
fn work(team: Team, owner: &str, books: Books, orders: &Receiver<Order>) {
    let (team, books, stop) = (Arc::new(team), Arc::new(Mutex::new(books)), Arc::new(AtomicBool::new(false)));
    let (theirs, ends, owner) = (books.clone(), stop.clone(), owner.to_string());
    let answers = thread::spawn(move || server::run(&team, &owner, &theirs, &ends));
    watch::run(&books, orders);
    stop.store(true, Ordering::Relaxed);
    let _ = answers.join();
}

/// Where Windows' orders go.
static ORDERS: OnceLock<Sender<Order>> = OnceLock::new();

fn orders() -> Receiver<Order> {
    let (give, take) = channel();
    let _ = ORDERS.set(give);
    take
}

fn order(what: Order) {
    if let Some(orders) = ORDERS.get() {
        let _ = orders.send(what);
    }
}

/// For tests: an ordinary program in an ordinary folder, with made-up events. It ends when
/// its input is closed, so never later than the test.
#[cfg(feature = "trial")]
fn practice(folder: std::path::PathBuf, pipe: String) -> ExitCode {
    modest::give_up_what_is_not_needed();
    end_with_any_fault();
    let me = people::signed_in().into_values().find(|sid| books::is_person(sid));
    let Some(me) = me else { return ExitCode::from(2) };
    static ME: OnceLock<String> = OnceLock::new();
    let me = ME.get_or_init(|| me);
    let fence: books::Fence = |folder, sid| alefwall_service::fence::fence_for(folder, sid, ME.get().unwrap());
    let orders = orders();
    thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        order(Order::Stop);
    });
    let books = Books::new(folder.join("data"), fence);
    let _ = std::fs::create_dir_all(folder.join("data").join("people"));
    work(Team::practice(folder, format!(r"\\.\pipe\{pipe}")), me, books, &orders);
    ExitCode::SUCCESS
}
