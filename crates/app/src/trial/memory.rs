//! Lists what this process's own memory is used for: its heaps by size of block, and the other
//! private parts by kind.

use std::{collections::BTreeMap, ffi::c_void, fmt::Write};

use windows::Win32::System::{
    Memory::{
        GetProcessHeaps, HeapLock, HeapUnlock, HeapWalk, MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_WRITECOPY,
        PAGE_GUARD, PAGE_READWRITE, PAGE_WRITECOPY, PROCESS_HEAP_ENTRY, VirtualQuery,
    },
    SystemServices::PROCESS_HEAP_ENTRY_BUSY,
};

pub fn list() -> String {
    let (mut sizes, mut large) = (BTreeMap::<u32, (usize, usize)>::new(), Vec::new());
    let mut heaps = [Default::default(); 64];
    // SAFETY: only questions about this process. Nothing is asked of a heap for more room while it is locked,
    // because the lists have theirs already or are filled from a fixed one.
    let count = unsafe { GetProcessHeaps(&mut heaps) } as usize;
    let mut blocks: Vec<(usize, bool)> = Vec::with_capacity(400_000);
    let mut places: Vec<usize> = Vec::with_capacity(400_000);
    for heap in &heaps[..count.min(64)] {
        let mut entry = PROCESS_HEAP_ENTRY::default();
        // SAFETY: as above.
        unsafe {
            let _ = HeapLock(*heap);
            while blocks.len() < blocks.capacity() && HeapWalk(*heap, &mut entry).is_ok() {
                places.push(entry.lpData as usize);
                blocks.push((entry.cbData as usize, u32::from(entry.wFlags) & PROCESS_HEAP_ENTRY_BUSY != 0));
            }
            let _ = HeapUnlock(*heap);
        }
    }
    let mut out = String::new();
    // The most frequent sizes, and how a few of each begin.
    let mut exact = BTreeMap::<usize, Vec<usize>>::new();
    blocks.iter().zip(&places).filter(|(block, _)| block.1).for_each(|(block, at)| exact.entry(block.0).or_default().push(*at));
    let mut exact: Vec<_> = exact.into_iter().collect();
    exact.sort_by_key(|(size, all)| std::cmp::Reverse(size * all.len()));
    for (size, all) in exact.iter().filter(|one| one.0 < 24_000).take(40) {
        _ = writeln!(out, "size {size}: {} times, {} KB", all.len(), size * all.len() / 1024);
        for at in all.iter().step_by(all.len() / 4 + 1) {
            // SAFETY: a block of this process. Another thread may just give it back, which only a test risks.
            let begins = unsafe { std::slice::from_raw_parts(*at as *const u8, (*size).min(200)) };
            _ = writeln!(out, "    {}", begins.iter().map(|&b| if (32..127).contains(&b) { b as char } else { '.' }).collect::<String>());
        }
    }
    let free: usize = blocks.iter().filter(|block| !block.1).map(|block| block.0).sum();
    for &(size, _) in blocks.iter().filter(|block| block.1) {
        let kind = sizes.entry(size.next_power_of_two().ilog2()).or_default();
        *kind = (kind.0 + 1, kind.1 + size);
        if size >= 24_000 {
            large.push(size);
        }
    }
    for (power, (count, bytes)) in sizes {
        _ = writeln!(out, "heap blocks up to {:>9}: {count:>6}, {:>7} KB", 1u64 << power, bytes / 1024);
    }
    large.sort();
    _ = writeln!(out, "not used, in heaps: {} KB\nlarge: {:?}", free / 1024, large.iter().rev().take(60).collect::<Vec<_>>());

    let (mut at, mut kinds) = (0usize, BTreeMap::<&str, (usize, usize)>::new());
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let mut regions = Vec::new();
    let mut whole = BTreeMap::<usize, (usize, String)>::new();
    // SAFETY: only questions about this process.
    while unsafe { VirtualQuery(Some(at as *const c_void), &mut info, size_of_val(&info)) } != 0 {
        at = info.BaseAddress as usize + info.RegionSize;
        if info.State != MEM_COMMIT {
            continue;
        }
        if info.Type != MEM_IMAGE && info.Type != MEM_MAPPED {
            let part = whole.entry(info.AllocationBase as usize).or_default();
            part.0 += info.RegionSize;
            _ = write!(part.1, " {:x}:{}", info.Protect.0, info.RegionSize / 1024);
        } else if info.Type == MEM_IMAGE && [PAGE_READWRITE, PAGE_WRITECOPY].contains(&info.Protect) {
            let mut name = [0u16; 260];
            // SAFETY: room for the name.
            let n = unsafe { windows::Win32::System::LibraryLoader::GetModuleFileNameW(Some(windows::Win32::Foundation::HMODULE(info.AllocationBase)), &mut name) };
            let part = whole.entry(info.AllocationBase as usize).or_insert_with(|| (0, String::from_utf16_lossy(&name[..n as usize])));
            part.0 += info.RegionSize;
        }
        let kind = match info.Type {
            MEM_IMAGE if info.Protect == PAGE_READWRITE => "programs, written",
            MEM_IMAGE if [PAGE_WRITECOPY, PAGE_EXECUTE_WRITECOPY].contains(&info.Protect) => "programs, may be written",
            MEM_IMAGE => "programs, shared",
            MEM_MAPPED => "files, shared",
            _ if info.Protect.0 & PAGE_GUARD.0 != 0 => "stack guard",
            _ => "private",
        };
        let sum = kinds.entry(kind).or_default();
        *sum = (sum.0 + 1, sum.1 + info.RegionSize);
        if kind == "private" && info.RegionSize >= 200_000 {
            regions.push(info.RegionSize / 1024);
        }
    }
    for (kind, (count, bytes)) in kinds {
        _ = writeln!(out, "{kind}: {count}, {} KB", bytes / 1024);
    }
    regions.sort();
    let mut whole: Vec<_> = whole.into_values().collect();
    whole.sort_by_key(|part| std::cmp::Reverse(part.0));
    for (size, what) in whole { _ = writeln!(out, "part {} {}", size / 1024, what.chars().take(150).collect::<String>()); }
    _ = writeln!(out, "large private KB: {:?}", regions.iter().rev().collect::<Vec<_>>());
    out
}
