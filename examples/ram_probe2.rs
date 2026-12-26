use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;

fn main() {
    let path = std::env::args().nth(1).expect("uso: ram_probe2 <arquivo.z64>");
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
    cpu.run(2_000_000).unwrap();
    let ptr = cpu.bus.read32(0x8009_7E20);
    println!("*(0x80097E20) = 0x{:08X}", ptr);
    println!("*(ptr+4)      = 0x{:08X}", cpu.bus.read32(ptr.wrapping_add(4)));
    println!("*(0x80097E18) = 0x{:08X}", cpu.bus.read32(0x8009_7E18));
}
