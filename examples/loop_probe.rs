use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;
use std::collections::BTreeMap;

fn main() {
    let path = std::env::args().nth(1).expect("uso: loop_probe <arquivo.z64>");
    let raw = std::fs::read(&path).expect("não consegui ler");
    let rom = Rom::load(&raw).expect("ROM inválida");
    let boot = rom.header.entry_point;
    let mut bus = Bus::new();
    bus.rom = rom.data.clone();
    let phys = (boot & 0x1FFF_FFFF) as usize;
    let len = (RDRAM_SIZE - phys).min(0x100000).min(rom.data.len() - 0x1000);
    bus.rdram[phys..phys + len].copy_from_slice(&rom.data[0x1000..0x1000 + len]);
    let mut cpu = Cpu::new(bus);
    // Estado que o IPL3 real deixa pronto: tamanho da RDRAM em s6 e na área os_boot_config.
    cpu.gpr[22] = 0x0080_0000;
    cpu.bus.write32(0x8000_0300, 1);          // osTvType: NTSC
    cpu.bus.write32(0x8000_0318, 0x0080_0000); // osMemSize: 8 MiB
    cpu.pc = boot;
    cpu.next_pc = boot.wrapping_add(4);
    cpu.run(2_000_000).unwrap();
    // Amostra os PCs executados nas próximas 2000 instruções.
    let mut pcs: BTreeMap<u32, usize> = BTreeMap::new();
    for _ in 0..2000 {
        *pcs.entry(cpu.pc).or_insert(0) += 1;
        cpu.step().unwrap();
    }
    let log = cpu.bus.hw_log.borrow();
    println!("leituras de hardware registradas: {}", log.len());
    let mut seen: BTreeMap<u32, (usize, u32)> = BTreeMap::new();
    for (a, v, _) in log.iter() {
        let e = seen.entry(*a).or_insert((0, *v));
        e.0 += 1;
        e.1 = *v;
    }
    for (a, (n, v)) in &seen {
        println!("  0x{:08X} lido {:6}x, último valor 0x{:08X}", a, n, v);
    }
    println!("PCs mais executados (endereço, vezes):");
    let mut v: Vec<_> = pcs.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    for (pc, n) in v.iter().take(12) {
        println!("  0x{:08X} {:5}  instr {:08X}", pc, n, cpu.bus.read32(*pc));
    }
}
