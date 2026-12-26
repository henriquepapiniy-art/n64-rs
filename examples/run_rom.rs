use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;

fn main() {
    let path = std::env::args().nth(1).expect("uso: run_rom <arquivo.z64> [passos]");
    let steps: usize = std::env::args().nth(2).map(|s| s.parse().unwrap()).unwrap_or(100_000);
    let raw = std::fs::read(&path).expect("não consegui ler o arquivo");
    let rom = Rom::load(&raw).expect("ROM inválida");

    // Como o IPL3 faz no boot padrão: a ROM a partir do offset 0x1000 vai para
    // o endereço virtual 0x8000_0400 (físico 0x400).
    let mut bus = Bus::new();
    bus.rom = rom.data.clone();
    let len = (RDRAM_SIZE - 0x400).min(rom.data.len() - 0x1000);
    bus.rdram[0x400..0x400 + len].copy_from_slice(&rom.data[0x1000..0x1000 + len]);

    // Começa no código de boot (IPL3 em 0x8000_0400); o entry point do header aponta para código comprimido.
    let entry: u32 = 0x8000_0400;
    let mut cpu = Cpu::new(bus);
    cpu.pc = entry;
    cpu.next_pc = entry.wrapping_add(4);

    println!("entry point: 0x{:08X}", entry);
    match cpu.run(steps) {
        Ok(()) => println!("executou {} instruções sem erro; PC atual = 0x{:08X}", steps, cpu.pc),
        Err(e) => println!("parou: {:?}", e),
    }
    println!("PC atual = 0x{:08X}", cpu.pc);
}
