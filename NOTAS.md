# Estado atual

Majora's Mask roda 1,5 bilhão de instruções sem erro. O gráfico já desenha a máscara
com texturas RGBA16 (triângulos com amostragem por pixel).

## Gráfico (src/gfx.rs, HLE parcial)
- Triângulos com cor, Z-buffer, textura RGBA16 (um tile), fill rect.
- Textura ligada pelo G_TEXTURE (0xD7): bit 0x2 = ligado (visto no jogo).
- Retângulo de textura (0xE4) implementado, mas NÃO corrigiu os pontos vermelhos do fundo: causa ainda desconhecida.
- Falta:
  mais de um tile, texturas de 4/8/16 bits (CI), recorte, combinador de cores, transparência.

## Áudio e controle
- Não processados. Tarefas de áudio são aceitas e concluídas sem som.

## Comando
cargo run --release --example progress -- "CAMINHO/ROM.z64" 1500
