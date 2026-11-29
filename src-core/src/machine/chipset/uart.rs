// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/chipset/uart.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::machine::{PortsCalleeId, PortsPair};
use std::collections::VecDeque;

const UART_PENDING_TX: u8 = 2;
const UART_PENDING_LSR: u8 = 8;
const UART_PENDING_RX: u8 = 1;
const UART_PENDING_MSR: u8 = 4;
const UART_IRQ_RX_ENABLE: u8 = 1;
const UART_IRQ_MSR_ENABLE: u8 = 0x08;
const UART_WORDMASK: [u8; 4] = [0x1F, 0x3F, 0x7F, 0xFF];
const NUM_PORTS: usize = 8;

pub struct UartWriteResponse {
    pub mouse_mcr: Option<u8>,
}

pub struct Ins8250 {
    rx: u8,
    lsr: u8,
    dlab: u8,
    ien: u8,
    lcr: u8,
    mcr: u8,
    msr: u8,
    last_msr: u8,
    divisor: u16,
    irq: u8,
    pend_irq: u8,
    is_for_mouse: bool,
    rcvr_fifo: VecDeque<u8>,
    next_receive_cycle: u64,
    receive_period: u64,
}

pub type Uart = Ins8250;
impl Ins8250 {
    pub fn new() -> Uart {
        Uart {
            rx: 0,
            lsr: 0x60,
            dlab: 0,
            ien: 0,
            lcr: 0,
            mcr: 0,
            msr: 0,
            last_msr: 0,
            divisor: 96,
            irq: 0,
            pend_irq: 0,
            is_for_mouse: false,
            rcvr_fifo: VecDeque::new(),
            next_receive_cycle: 0,
            receive_period: 0,
        }
    }

    pub fn port_ranges(base: u16) -> (PortsPair, PortsPair) {
        let start: u16 = base;
        let range = start..(start + NUM_PORTS as u16);
        let read8_pair: PortsPair = (range.clone(), PortsCalleeId::UartReadPort);
        let write8_pair: PortsPair = (range, PortsCalleeId::UartWritePort);
        (read8_pair, write8_pair)
    }

    pub fn init(&mut self, irq: u8, is_for_mouse: bool) {
        self.irq = irq;
        self.lsr = 0x60; // THRE | TEMT
        if is_for_mouse {
            self.msr = 0xB0; // DSR|CD|RI High
        } else {
            self.msr = 0x30;
        }
        self.last_msr = self.msr; // prevent delta bits on first read
        self.is_for_mouse = is_for_mouse;
        self.receive_period = 0;
    }

    pub fn rxfifo_push(&mut self, value: u8) {
        self.rcvr_fifo.push_back(value);
    }

    pub fn receive_tick(&mut self, current_cycles: u64) -> Option<u8> {
        if self.rcvr_fifo.is_empty() {
            return None;
        }
        // Allow small jitter by processing one byte if we're near the target cycle.
        if current_cycles.saturating_add(10) < self.next_receive_cycle {
            return None;
        }
        self.rx = self.rcvr_fifo.pop_front().unwrap();
        self.lsr |= 0x01; // Data Ready
        let mut result = None;
        if self.mcr & 0x08 != 0 && self.ien & UART_IRQ_RX_ENABLE != 0 {
            self.pend_irq |= UART_PENDING_RX;
            result = Some(self.irq);
        }
        if current_cycles >= self.next_receive_cycle.saturating_add(self.receive_period) {
            self.next_receive_cycle = current_cycles.saturating_add(self.receive_period);
        } else {
            self.next_receive_cycle = self.next_receive_cycle.saturating_add(self.receive_period);
        }
        result
    }

    pub fn set_receive_period(&mut self, period_cycles: u64) {
        self.receive_period = period_cycles;
    }

    pub fn divisor(&self) -> u16 {
        self.divisor
    }

    pub fn set_msr(&mut self, value: u8) {
        if self.msr != value {
            self.msr = value;
            // OUT2 (MCR bit3) gates IRQ output on PC/AT compatible UARTs
            if self.mcr & 0x08 != 0 && (self.ien & UART_IRQ_MSR_ENABLE) != 0 {
                self.pend_irq |= UART_PENDING_MSR;
            }
        }
    }

    pub fn write_port(&mut self, portnum: u16, value: u8) -> UartWriteResponse {
        let mut response = UartWriteResponse { mouse_mcr: None };
        match portnum & 0x07 {
            0x00 => {
                if self.dlab == 0 {
                    let tx = value & UART_WORDMASK[(self.lcr & 0x03) as usize];
                    if self.mcr & 0x10 != 0 {
                        //loopback mode
                        self.rxfifo_push(tx);
                    }
                } else {
                    self.divisor = self.divisor & 0xFF00 | value as u16;
                }
            }
            0x01 => {
                //IEN
                if self.dlab == 0 {
                    self.ien = value;
                } else {
                    self.divisor = self.divisor & 0x00FF | (value as u16) << 8;
                }
            }
            0x03 => {
                //LCR
                self.lcr = value;
                self.dlab = value >> 7;
            }
            0x04 => {
                //MCR
                self.mcr = value;
                if self.is_for_mouse {
                    response.mouse_mcr = Some(value);
                }
            }
            _ => {}
        }
        response
    }

    pub fn read_port(&mut self, portnum: u16) -> (u8, Option<u8>) {
        let mut ret: (u8, Option<u8>) = (0, None);
        match portnum & 0x07 {
            0x00 => {
                ret.0 = if self.dlab == 0 {
                    self.lsr &= !0x01; // Clear Data Ready
                    self.pend_irq &= !UART_PENDING_RX;
                    self.rx
                } else {
                    self.divisor as u8
                };
            }
            0x01 => {
                //IEN
                ret.0 = if self.dlab == 0 {
                    self.ien
                } else {
                    (self.divisor >> 8) as u8
                };
            }
            0x02 => {
                // IIR
                ret.0 = if self.pend_irq != 0 { 0x00 } else { 0x01 };
                match self.pend_irq {
                    v if v & UART_PENDING_LSR != 0 => {
                        ret.0 |= 0x06;
                    }
                    v if v & UART_PENDING_RX != 0 => {
                        ret.0 |= 0x04;
                    }
                    v if v & UART_PENDING_TX != 0 => {
                        ret.0 |= 0x02;
                        self.pend_irq &= !UART_PENDING_TX;
                        if self.mcr & 0x08 != 0 && self.pend_irq != 0 {
                            ret.1 = Some(self.irq);
                        }
                    }
                    v if v & UART_PENDING_MSR != 0 => {
                        // Modem Status interrupt ID = 0x00
                    }
                    _ => {}
                }
            }
            0x03 => {
                //LCR
                ret.0 = self.lcr;
            }
            0x04 => {
                //MCR
                ret.0 = self.mcr;
            }
            0x05 => {
                // LSR
                ret.0 = self.lsr | 0x60;
                self.pend_irq &= !UART_PENDING_LSR;
                // Clear error bits on read (real UART behavior)
                self.lsr &= 0x61; // Keep DR(0x01), THRE(0x20), TEMT(0x40)
            }
            0x06 => {
                //MSR
                ret.0 = self.msr & 0xF0;
                //calculate deltas:
                ret.0 |= if (self.msr & 0x80) != (self.last_msr & 0x80) {
                    0x08
                } else {
                    0x00
                };
                ret.0 |= if (self.msr & 0x20) != (self.last_msr & 0x20) {
                    0x02
                } else {
                    0x00
                };
                ret.0 |= if (self.msr & 0x10) != (self.last_msr & 0x10) {
                    0x01
                } else {
                    0x00
                };
                ret.0 |= if (self.msr & 0x40) != (self.last_msr & 0x40) {
                    0x04
                } else {
                    0x00
                };
                self.last_msr = self.msr;
                self.pend_irq &= !UART_PENDING_MSR;
            }
            0x07 => {
                ret.0 = 0xFF; // uart->scratch;
            }
            _ => {}
        }
        ret
    }
}
