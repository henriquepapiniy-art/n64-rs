# Estado atual

Majora's Mask: 600 milhões de instruções sem erro. O jogo envia tarefas ao RSP
(185 de gráfico, 365 de áudio), configura o VI (largura 320) e recebe interrupções.

Já desenha o logo do N64 e a máscara girando (cor lisa, sem textura).

## O que é falso ou incompleto
- Gráfico: HLE parcial (src/gfx.rs); sem textura, combinador, transparência, recorte nem luz real.
- Controle: o PIF só ecoa a memória; não há botões.
- FPU: modo FR=0 implementado; faltam exceções e arredondamento configurável.
- Tempos de DMA e interrupções são aproximados. Sem TLB.

## Próximo passo
Texturas e retângulos texturizados (logos e textos), depois o app Android.

## Comando
cargo run --release --example progress -- "CAMINHO/ROM.z64" 600
