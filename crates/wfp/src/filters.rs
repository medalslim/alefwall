//! Turns a plan into filters, as plain data. What they do can be checked without Windows.

use alefwall_engine::Plan;
use alefwall_rules::{File, Service};

/// Where Windows asks: before a program connects, and before it takes a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Out4,
    Out6,
    In4,
    In6,
}

impl Layer {
    pub const ALL: [Self; 4] = [Self::Out4, Self::Out6, Self::In4, Self::In6];

    pub fn is_v6(self) -> bool {
        matches!(self, Self::Out6 | Self::In6)
    }
}

/// What a filter is about.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// This PC talking to itself.
    Loopback,
    /// How the PC gets its address: UDP from this port here to that port there.
    Address { here: u16, there: u16 },
    /// Windows' kernel. Kernel VPNs, and finding neighbours in the network, are in it too.
    Kernel,
    Program(File),
    /// One service in a program that others share.
    Service(File, Service),
    Everything,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub layer: Layer,
    pub what: What,
    pub block: bool,
    /// Of the filters that fit, the heaviest decides. 0 to 15.
    pub weight: u8,
}

/// All filters for this plan. None at all if there is nothing to block.
pub fn filters(plan: &Plan) -> Vec<Filter> {
    if plan.is_nothing() {
        return Vec::new();
    }
    let mut all = Vec::new();
    for layer in Layer::ALL {
        let mut add = |what, block, weight| all.push(Filter { layer, what, block, weight });
        add(What::Loopback, false, 15);
        // In both modes, so that no rule can ever take the PC's address or its neighbours away.
        let (here, there) = if layer.is_v6() { (546, 547) } else { (68, 67) };
        add(What::Address { here, there }, false, 14);
        add(What::Kernel, false, 14);
        if plan.others_blocked {
            plan.allowed().for_each(|file| add(What::Program(file.clone()), false, 10));
            add(What::Everything, true, 1);
        }
        // Heavier than an allowed program, because the shared one is always allowed.
        plan.services().iter().for_each(|(file, service)| add(What::Service(file.clone(), *service), true, 12));
        plan.blocked().for_each(|file| add(What::Program(file.clone()), true, 8));
    }
    all
}
