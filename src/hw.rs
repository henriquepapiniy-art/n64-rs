//! Registradores do RCP: interrupções (MI), vídeo, áudio, controle e RSP.
//!
//! O RSP e o RDP ainda não são emulados: toda tarefa enviada é marcada como
//! concluída sem produzir imagem nem som.

pub const INTR_SP: u32 = 1 << 0;
pub const INTR_SI: u32 = 1 << 1;
pub const INTR_AI: u32 = 1 << 2;
pub const INTR_VI: u32 = 1 << 3;
pub const INTR_PI: u32 = 1 << 4;
pub const INTR_DP: u32 = 1 << 5;

/// Instruções por quadro (aproximação: 93,75 MHz / 60).
const FRAME: u64 = 1_562_500;

pub struct Hw {
    pub intr: u32,
    pub mask: u32,
    cycles: u64,
    events: Vec<(u64, u32)>,
    /// DMEM + IMEM do RSP.
    pub sp_mem: Vec<u8>,
    sp_mem_addr: u32,
    sp_dram_addr: u32,
    sp_status: u32,
    si_dram: u32,
    pif_ram: [u8; 64],
    pub vi_origin: u32,
    pub gfx: crate::gfx::Gfx,
    pub vi_width: u32,
    /// Diagnóstico: tarefas do RSP por tipo (1 = gráfico, 2 = áudio).
    pub tasks: [u64; 8],
    /// Diagnóstico: quantas interrupções de cada bit foram geradas.
    pub raised: [u64; 6],
}

impl Hw {
    pub fn new() -> Self {
        Hw {
            intr: 0,
            mask: 0,
            cycles: 0,
            events: Vec::new(),
            sp_mem: vec![0; 0x2000],
            sp_mem_addr: 0,
            sp_dram_addr: 0,
            sp_status: 1, // RSP parado
            si_dram: 0,
            pif_ram: [0; 64],
            vi_origin: 0,
            gfx: crate::gfx::Gfx::new(),
            vi_width: 0,
            tasks: [0; 8],
            raised: [0; 6],
        }
    }

    pub fn irq(&self) -> bool {
        self.intr & self.mask != 0
    }

    fn raise(&mut self, bit: u32) {
        self.intr |= bit;
        self.raised[bit.trailing_zeros() as usize] += 1;
    }

    pub fn schedule(&mut self, bit: u32, delay: u64) {
        self.events.push((self.cycles + delay, bit));
    }

    pub fn tick(&mut self) {
        self.cycles += 1;
        if self.cycles % FRAME == 0 {
            self.raise(INTR_VI);
        }
        let mut i = 0;
        while i < self.events.len() {
            if self.events[i].0 <= self.cycles {
                let (_, bit) = self.events.swap_remove(i);
                self.raise(bit);
            } else {
                i += 1;
            }
        }
    }

    pub fn read(&self, p: u32) -> u32 {
        match p {
            0x0400_0000..=0x0400_1FFF => {
                let o = (p - 0x0400_0000) as usize & !3;
                u32::from_be_bytes(self.sp_mem[o..o + 4].try_into().unwrap())
            }
            0x0404_0010 => self.sp_status,
            0x0430_0004 => 0x0202_0102, // MI_VERSION
            0x0430_0008 => self.intr,
            0x0430_000C => self.mask,
            0x0440_0004 => self.vi_origin,
            0x0440_0008 => self.vi_width,
            0x0440_0010 => ((self.cycles % FRAME) * 525 / FRAME) as u32, // VI_CURRENT
            0x0460_0010 => (self.intr & INTR_PI != 0) as u32 * 8,
            0x0480_0018 => (self.intr & INTR_SI != 0) as u32 * 0x1000,
            0x1FC0_07C0..=0x1FC0_07FF => {
                let o = (p - 0x1FC0_07C0) as usize & !3;
                u32::from_be_bytes(self.pif_ram[o..o + 4].try_into().unwrap())
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, p: u32, v: u32, rdram: &mut [u8]) {
        match p {
            0x0400_0000..=0x0400_1FFF => {
                let o = (p - 0x0400_0000) as usize & !3;
                self.sp_mem[o..o + 4].copy_from_slice(&v.to_be_bytes());
            }
            0x0404_0000 => self.sp_mem_addr = v & 0x1FFF,
            0x0404_0004 => self.sp_dram_addr = v & 0x00FF_FFFF,
            0x0404_0008 => {
                // DMA RDRAM -> memória do RSP (sem "skip"/"count").
                let len = ((v & 0xFFF) as usize | 7) + 1;
                for i in 0..len {
                    let src = self.sp_dram_addr as usize + i;
                    let dst = (self.sp_mem_addr as usize + i) & 0x1FFF;
                    self.sp_mem[dst] = rdram.get(src).copied().unwrap_or(0);
                }
            }
            0x0404_0010 => self.write_sp_status(v, rdram),
            0x0430_0000 => {
                if v & 0x800 != 0 {
                    self.intr &= !INTR_DP;
                }
            }
            0x0430_000C => {
                // Pares de bits: (limpa, seta) para cada uma das 6 interrupções.
                for i in 0..6 {
                    if v & (1 << (2 * i)) != 0 {
                        self.mask &= !(1 << i);
                    }
                    if v & (2 << (2 * i)) != 0 {
                        self.mask |= 1 << i;
                    }
                }
            }
            0x0440_0004 => self.vi_origin = v & 0x00FF_FFFF,
            0x0440_0008 => self.vi_width = v & 0xFFF,
            0x0440_0010 => self.intr &= !INTR_VI,
            0x0450_0004 => self.schedule(INTR_AI, FRAME),
            0x0450_000C => self.intr &= !INTR_AI,
            0x0460_0010 => {
                if v & 2 != 0 {
                    self.intr &= !INTR_PI;
                }
            }
            0x0480_0000 => self.si_dram = v & 0x00FF_FFFF,
            0x0480_0004 => {
                // PIF -> RDRAM
                let a = self.si_dram as usize;
                if let Some(dst) = rdram.get_mut(a..a + 64) {
                    dst.copy_from_slice(&self.pif_ram);
                }
                self.schedule(INTR_SI, 1_000);
            }
            0x0480_0010 => {
                // RDRAM -> PIF
                let a = self.si_dram as usize;
                if let Some(src) = rdram.get(a..a + 64) {
                    self.pif_ram.copy_from_slice(src);
                }
                self.schedule(INTR_SI, 1_000);
            }
            0x0480_0018 => self.intr &= !INTR_SI,
            0x1FC0_07C0..=0x1FC0_07FF => {
                let o = (p - 0x1FC0_07C0) as usize & !3;
                self.pif_ram[o..o + 4].copy_from_slice(&v.to_be_bytes());
            }
            _ => {}
        }
    }

    fn write_sp_status(&mut self, v: u32, rdram: &mut [u8]) {
        let was_halted = self.sp_status & 1 != 0;
        if v & 0x1 != 0 {
            self.sp_status &= !1;
        }
        if v & 0x2 != 0 {
            self.sp_status |= 1;
        }
        if v & 0x4 != 0 {
            self.sp_status &= !2;
        }
        if v & 0x8 != 0 {
            self.intr &= !INTR_SP;
        }
        // Sinais 0..7: pares (limpa, seta) a partir do bit 9; status a partir do bit 7.
        for i in 0..8 {
            if v & (1 << (9 + 2 * i)) != 0 {
                self.sp_status &= !(1 << (7 + i));
            }
            if v & (1 << (10 + 2 * i)) != 0 {
                self.sp_status |= 1 << (7 + i);
            }
        }
        if was_halted && self.sp_status & 1 == 0 {
            // Tipo da tarefa: primeiro campo da OSTask em DMEM 0xFC0.
            let kind = self.read(0x0400_0FC0);
            self.tasks[(kind & 7) as usize] += 1;
            // Sem RSP/RDP: conclui na hora (halt, broke, sinal 2 = tarefa feita).
            self.sp_status |= 1 | 2 | (1 << 9);
            self.schedule(INTR_SP, 1_000);
            if kind == 1 {
                let list = self.read(0x0400_0FF0); // OSTask.data_ptr
                self.gfx.run(rdram, list);
                self.schedule(INTR_DP, 2_000);
            }
        }
    }
}

impl Default for Hw {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_pairs_and_irq() {
        let mut h = Hw::new();
        h.write(0x0430_000C, 2 << 6, &mut []); // habilita VI
        assert_eq!(h.mask, INTR_VI);
        for _ in 0..FRAME {
            h.tick();
        }
        assert!(h.irq());
        h.write(0x0440_0010, 0, &mut []);
        assert!(!h.irq());
    }

    #[test]
    fn starting_rsp_counts_task_and_completes() {
        let mut h = Hw::new();
        h.write(0x0400_0FC0, 1, &mut []);
        h.write(0x0404_0010, 1, &mut []);
        assert_eq!(h.tasks[1], 1);
        assert_eq!(h.sp_status & 3, 3);
    }
}
