use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;
use std::collections::BTreeMap;

fn main() {
    let path = std::env::args().nth(1).expect("uso: histogram <arquivo.z64>");
    let raw = std::fs::read(&path).expect("não consegui ler");
    let rom = Rom::load(&raw).expect("ROM inválida");
    let mut bus = Bus::new();
    bus.rom = rom.data.clone();
    let len = (RDRAM_SIZE - 0x400).min(rom.data.len() - 0x1000);
    bus.rdram[0x400..0x400 + len].copy_from_slice(&rom.data[0x1000..0x1000 + len]);
    let mut cpu = Cpu::new(bus);
    cpu.pc = 0x8000_0400;
    cpu.next_pc = 0x8000_0404;
    let mut hist: BTreeMap<(u32, u32), (usize, u32)> = BTreeMap::new();
    for _ in 0..20_000 {
        let pc = cpu.pc;
        let instr = cpu.bus.read32(pc);
        let op = instr >> 26;
        let key = if op == 0 { (0, instr & 0x3F) } else { (op, 0) };
        let e = hist.entry(key).or_insert((0, pc));
        e.0 += 1;
        if cpu.step().is_err() { break; }
    }
    for ((op, f), (n, first)) in &hist {
        println!("op 0x{:02X} funct 0x{:02X}: {:6} vezes (primeira em 0x{:08X})", op, f, n, first);
    }
}
