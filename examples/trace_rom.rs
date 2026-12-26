use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;
use std::collections::VecDeque;

fn main() {
    let path = std::env::args().nth(1).expect("uso: trace_rom <arquivo.z64>");
    let raw = std::fs::read(&path).expect("não consegui ler o arquivo");
    let rom = Rom::load(&raw).expect("ROM inválida");
    let mut bus = Bus::new();
    bus.rom = rom.data.clone();
    let len = (RDRAM_SIZE - 0x400).min(rom.data.len() - 0x1000);
    bus.rdram[0x400..0x400 + len].copy_from_slice(&rom.data[0x1000..0x1000 + len]);
    let entry: u32 = std::env::args().nth(2).map(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()).unwrap_or(rom.header.entry_point);
    let mut cpu = Cpu::new(bus);
    cpu.pc = entry;
    cpu.next_pc = entry.wrapping_add(4);

    let mut ring: VecDeque<(u32, u32, u64, u64)> = VecDeque::new();
    let mut count = 0usize;
    loop {
        let pc = cpu.pc;
        let instr = cpu.bus.read32(pc);
        let ra = cpu.gpr[31];
        let sp = cpu.gpr[29];
        ring.push_back((pc, instr, ra, sp));
        if ring.len() > 12 { ring.pop_front(); }
        if let Err(e) = cpu.step() {
            println!("parou após {} instruções: {:?}", count, e);
            for (p, i, ra, sp) in &ring {
                println!("  0x{:08X}: {:08X}   ra=0x{:016X} sp=0x{:016X}", p, i, ra, sp);
            }
            break;
        }
        count += 1;
        if count > 5_000_000 { println!("limite atingido"); break; }
    }
}
