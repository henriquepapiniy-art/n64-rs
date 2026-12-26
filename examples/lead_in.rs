use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;
use std::collections::VecDeque;

fn main() {
    let path = std::env::args().nth(1).expect("uso: lead_in <arquivo.z64>");
    let raw = std::fs::read(&path).expect("não consegui ler");
    let rom = Rom::load(&raw).expect("ROM inválida");
    let boot = rom.header.entry_point;
    let mut bus = Bus::new();
    bus.rom = rom.data.clone();
    let phys = (boot & 0x1FFF_FFFF) as usize;
    let len = (RDRAM_SIZE - phys).min(0x100000).min(rom.data.len() - 0x1000);
    bus.rdram[phys..phys + len].copy_from_slice(&rom.data[0x1000..0x1000 + len]);
    let mut cpu = Cpu::new(bus);
    cpu.pc = boot;
    cpu.next_pc = boot.wrapping_add(4);
    let mut ring: VecDeque<(u32, u32, [u64; 32])> = VecDeque::new();
    for _ in 0..5_000_000 {
        if cpu.pc == 0x8008_05C0 {
            break;
        }
        ring.push_back((cpu.pc, cpu.bus.read32(cpu.pc), cpu.gpr));
        if ring.len() > 40 {
            ring.pop_front();
        }
        if cpu.step().is_err() {
            println!("erro antes do laço");
            break;
        }
    }
    println!("chegou em 0x{:08X}; últimas instruções:", cpu.pc);
    for (pc, i, g) in &ring {
        println!("  0x{:08X}: {:08X}  ra={:016X} v0={:016X} a0={:016X}", pc, i, g[31], g[2], g[4]);
    }
}
