use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;

fn main() {
    let path = std::env::args().nth(1).expect("uso: dump_after_boot <arquivo.z64>");
    let raw = std::fs::read(&path).expect("não consegui ler o arquivo");
    let rom = Rom::load(&raw).expect("ROM inválida");
    let mut bus = Bus::new();
    bus.rom = rom.data.clone();
    let len = (RDRAM_SIZE - 0x400).min(rom.data.len() - 0x1000);
    bus.rdram[0x400..0x400 + len].copy_from_slice(&rom.data[0x1000..0x1000 + len]);
    let mut cpu = Cpu::new(bus);
    cpu.pc = 0x8000_0400;
    cpu.next_pc = 0x8000_0404;
    // Executa até o primeiro salto para fora do boot (0x80080060).
    for _ in 0..1_000_000 {
        if cpu.pc == 0x8008_0060 {
            break;
        }
        if cpu.step().is_err() {
            break;
        }
    }
    println!("PC = 0x{:08X}", cpu.pc);
    for a in (0x8008_0000u32..0x8008_0040).step_by(4) {
        println!("0x{:08X}: {:08X}", a, cpu.bus.read32(a));
    }
}
