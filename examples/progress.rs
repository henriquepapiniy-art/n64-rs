use n64_rs::cpu::{Bus, Cpu, RDRAM_SIZE};
use n64_rs::rom::Rom;

fn main() {
    let path = std::env::args().nth(1).expect("uso: progress <arquivo.z64> [milhões]");
    let millions: u64 = std::env::args().nth(2).map(|s| s.parse().unwrap()).unwrap_or(300);
    let raw = std::fs::read(&path).expect("não consegui ler");
    let rom = Rom::load(&raw).expect("ROM inválida");
    let boot = rom.header.entry_point;
    let mut bus = Bus::new();
    bus.rom = rom.data.clone();
    let phys = (boot & 0x1FFF_FFFF) as usize;
    let len = (RDRAM_SIZE - phys).min(0x100000).min(rom.data.len() - 0x1000);
    bus.rdram[phys..phys + len].copy_from_slice(&rom.data[0x1000..0x1000 + len]);
    bus.write32(0x8000_0300, 1); // NTSC
    bus.write32(0x8000_0318, RDRAM_SIZE as u32);
    let mut cpu = Cpu::new(bus);
    cpu.cop0[12] = 0x3400_0000;
    cpu.pc = boot;
    cpu.next_pc = boot.wrapping_add(4);
    let total = millions * 1_000_000;
    let mut n = 0u64;
    let mut err = None;
    while n < total {
        if let Err(e) = cpu.step() {
            err = Some(e);
            break;
        }
        n += 1;
        // Salva o framebuffer exibido de tempos em tempos.
        if n % 100_000_000 == 0 {
            let h = &cpu.bus.hw;
            let (o, w) = (h.vi_origin as usize, h.vi_width as usize);
            let o = o.saturating_sub(w * 2);
            let mut ppm = format!("P6\n{w} 240\n255\n").into_bytes();
            for i in 0..w * 240 {
                let a = o + i * 2;
                let v = cpu.bus.rdram.get(a..a + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
                for sh in [11, 6, 1] {
                    ppm.push((((v >> sh) & 31) << 3) as u8);
                }
            }
            std::fs::write(format!("/tmp/frames/{:03}.ppm", n / 1_000_000), ppm).ok();
            println!("{}M: triângulos={} retângulos={}", n / 1_000_000, h.gfx.triangles, h.gfx.rects);
        }
    }
    let h = &cpu.bus.hw;
    println!("instruções: {n}  PC=0x{:08X}  erro={:X?}", cpu.pc, err);
    println!("interrupções [SP,SI,AI,VI,PI,DP]: {:?}  máscara=0x{:02X}", h.raised, h.mask);
    println!("pixels vermelhos por origem [cor, textura, texrect, -]: {:?}", h.gfx.red_by_src);
    for t in 0..8 { println!("tile {t}: pixels vermelhos={} w,h,tmem={:?}", h.gfx.red_by_tile[t], h.gfx.tile_info(t)); }
    println!("triângulos texturizados: {}  geometria={:08X}", h.gfx.textured, h.gfx.geom_last);
    println!("tex_on={} tile(w,h,linha,w0)={:?}", h.gfx.tex_on, h.gfx.tile_dbg);
    for (k, v) in &h.gfx.d7 { println!("D7 w0 low16={:04X} w1={:08X}", k, v); }
    for (a,b) in h.gfx.log_rdp.iter().rev().take(60).rev() { println!("RDP {:08X} {:08X}", a, b); }
    let top: Vec<String> = (0..256).filter(|&i| h.gfx.cmds[i] > 0).map(|i| format!("{:02X}:{}", i, h.gfx.cmds[i])).collect();
    println!("comandos: {}", top.join(" "));
    println!("tarefas RSP (índice = tipo): {:?}", h.tasks);
    println!("VI origin=0x{:06X} largura={}", h.vi_origin, h.vi_width);
}
