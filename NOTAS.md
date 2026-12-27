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

## Pontos vermelhos do fundo (investigação)
- Não são causados por E4 (texrect): corrigi a origem de s/t (vem do F1 / G_RDPHALF_2) e a imagem não mudou.
- Não são causados pelo LOADBLOCK (F3): corrigido o tamanho, imagem praticamente igual.
- Hipóteses não testadas: fundo desenhado por triângulos com cor (fill) ou por fill rect com tile errado;
  tile line/stride (SETTILE) ignorado; formato CI/IA não tratado.

## Pontos vermelhos: diagnóstico atualizado
- Origem medida: 78253 pixels vermelhos vêm de TRIÂNGULOS TEXTURIZADOS (nenhum de cor lisa, nenhum de texrect).
- Implementado: 8 tiles com endereço TMEM próprio (SETTILE/SETTILESIZE/LOADBLOCK por índice de tile, D7 escolhe o tile).
  Resultado idêntico: o tile usado por esses triângulos não muda com isso.
- Próximas hipóteses: (a) SETTILESIZE lido errado (campo uls/ult/lrs/lrt em 10.2 ou índice de tile);
  (b) coordenadas s,t dos vértices (divisão por 32 ou por w no triângulo, ou perspectiva não corrigida);
  (c) dados do TMEM carregados do endereço errado (SETIMG/LOADBLOCK).

## Atualização: CI4 corrigido
- Tile 0 é CI4 (formato 2, tamanho 0). Passei a decodificar CI4/CI8 com a paleta do LOADTLUT (F0).
- Resultado: a faixa densa de pontos vermelhos sumiu. Restam pontos espalhados (provável palette/índice ou outro tile).
- Medição com limiar mais baixo (R>100, G<60, B<60): ainda 481 mil pixels vermelhos, todos do tile 0 (CI4).
  Suspeitas: LOADTLUT carrega 512 bytes fixos (o número de cores deveria vir do comando, campo lrs/count);
  paleta por pal (p*16) pode estar com deslocamento errado. Próximo passo: ler o count do LOADTLUT e checar o índice.
