use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;

fn main() {
    let path = std::env::args().nth(1).expect("uso: run_rom <arquivo.z64> [passos]");
    let steps: usize = std::env::args().nth(2).map(|s| s.parse().unwrap()).unwrap_or(100_000);
    let raw = std::fs::read(&path).expect("não consegui ler o arquivo");
    let rom = Rom::load(&raw).expect("ROM inválida");

    // Simplificação: copia os primeiros 8 MiB da ROM para a RDRAM em 0x0000_0000.
    let mut bus = Bus::new();
    bus.rdram.copy_from_slice(&rom.data[..RDRAM_SIZE]);

    let entry = rom.header.entry_point;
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
