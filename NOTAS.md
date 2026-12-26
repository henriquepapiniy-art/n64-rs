# Estado atual

Majora's Mask: 600 milhões de instruções sem erro. O jogo envia tarefas ao RSP
(185 de gráfico, 365 de áudio), configura o VI (largura 320) e recebe interrupções.

## O que é falso ou incompleto
- RSP e RDP: cada tarefa é marcada como concluída na hora. Não há imagem nem som.
- Controle: o PIF só ecoa a memória; não há botões.
- FPU: falta o modo FR=0 (registradores pareados), que jogos de N64 usam.
- Tempos de DMA e interrupções são aproximados. Sem TLB.

## Próximo passo
Ler as tarefas de gráfico (OSTask em DMEM 0xFC0) e interpretar a display list
(microcódigo F3DEX2), desenhando no framebuffer apontado pelo VI.

## Comando
cargo run --release --example progress -- "CAMINHO/ROM.z64" 600
