mod cbus;
mod chipset;
mod cpu;
mod data_bus;
mod machine_definition;
mod machine_impl;
mod memory_map;
pub mod modules;

#[cfg(debug_assertions)]
mod debug_probe;
#[cfg(test)]
mod pc98_tests;
mod ports;
mod timing;

pub use cbus::{CbusAction, CbusDevice, CbusDeviceKind, CbusIoCtx, CbusSlotId, CbusSlotInfo};
pub use chipset::pc98_sys::PC98_DEFAULT_DIPSW;
pub use cpu::CpuModel;
pub use machine_definition::{
    AudioVolumeConfig, Machine, MachineConfig, Pc98Config, Pc98FddImage, ResetKind,
};
pub use memory_map::PC98_DEFAULT_MEMSW;
pub use ports::PortsCalleeId;
pub use timing::Timing;
