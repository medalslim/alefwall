//! Test helper, read-only: prints every WFP provider, sublayer and filter that
//! Windows lets us read, one per line, so two lists can be compared.

use alefwall_recovery::{Engine, WfpError};

fn main() -> Result<(), WfpError> {
    let mut lines: Vec<_> = Engine::open()?
        .list_all()?
        .iter()
        .map(|o| {
            let provider = o.provider.map_or("-".into(), |p| format!("{p:?}"));
            format!(
                "{:?}\t{:?}\t{provider}\t{}",
                o.kind,
                o.key,
                o.name.replace(['\r', '\n', '\t'], " ")
            )
        })
        .collect();
    lines.sort();
    lines.iter().for_each(|line| println!("{line}"));
    Ok(())
}
