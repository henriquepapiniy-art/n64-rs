# Notas de investigação

## O laço em 0x800805C0 é provavelmente o thread ocioso (idle) do libultra
- 0x800805B8 chama 0x8008FC00 com a0 = 0 e a1 = 0, e depois faz `while(1)`.
- 0x8008FC00 lê o ponteiro em 0x80097E20 (parece __osRunningThread), compara o campo +4 (prioridade)
  com a1 e retorna cedo se forem iguais; usa o campo +0x10 (estado). Isso bate com osSetThreadPri.
- `osSetThreadPri(NULL, 0); for(;;);` é o padrão do idle: os outros threads rodam por interrupção.
- Portanto, o próximo passo é entregar as interrupções do MI/VI (MI_INTR, MI_INTR_MASK,
  registradores do VI, Cause IP2). Hoje só existe a interrupção por timer.
- A identificação é uma inferência pela estrutura do código, ainda não confirmada.
