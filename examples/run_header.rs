use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;

// IPL3 copia 1 MiB da ROM (offset 0x1000) para o endereço de boot do header e pula para lá.
fn main() {
    let path = std::env::args().nth(1).expect("uso: run_header <arquivo.z64> [passos]");
    let steps: usize = std::env::args().nth(2).map(|s| s.parse().unwrap()).unwrap_or(2_000_000);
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
    println!("boot = 0x{:08X}", boot);
    match cpu.run(steps) {
        Ok(()) => println!("executou {} instruções; PC = 0x{:08X}", steps, cpu.pc),
        Err(e) => println!("parou: {:?}; PC = 0x{:08X}", e, cpu.pc),
    }
}
