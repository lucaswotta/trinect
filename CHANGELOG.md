# Changelog

Mudanças do Trinect por versão, no formato de [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/). As versões seguem [SemVer](https://semver.org/lang/pt-BR/).

## [Não lançado]

## [1.2.0] - 2026-12-20

### Adicionado

- IA pelo MCP: `trinect mcp` é um servidor MCP por stdio que repassa as chamadas à janela aberta, por um canal local que só aceita o usuário dono da janela. Liga em Configurações > MCP, desligado por padrão; desligado, a janela não abre o canal. `listar_conexoes` lista o catálogo sem senhas nem chaves, também com a janela fechada. O topo da janela mostra "Claude está usando o Trinect" enquanto um cliente está conectado. Com o MCP ligado, a IA alcança todo o catálogo, inclusive as conexões de equipe.
- MCP: `abrir_conexao` abre uma conexão do catálogo ou um endereço avulso numa aba, só com SSH e SFTP, e espera conectar; a senha que faltar é digitada pelo usuário na janela. `sessao_atual`, `listar_sessoes`, `fechar_sessao` e `resumo_maquina` dão as abas abertas com observações, tags e grupo da conexão.
- MCP: `executar_comando` roda num canal SSH próprio e devolve saída e código de saída. Comandos de leitura da lista `read_commands` do `preferences.toml`, sem encadear outro, rodam direto; os demais pedem Permitir na janela, com a máquina, o comando e as palavras perigosas. `executar_comando_salvo`, `terminal_ler`, `terminal_digitar` (pede Permitir) e `aguardar`.
- MCP: arquivos por SFTP. `listar_arquivos`, `ler_arquivo` (fim do arquivo, até 1 MB, `.gz` descompactado no servidor) e `baixar_arquivo` (para Downloads, sem sobrescrever) rodam direto; `enviar_arquivo` e `renomear_arquivo` pedem Permitir, `apagar_arquivo` pede sempre.
- MCP: tela e tarefas. `liberar_tela` pede acesso à tela (VNC) da aba; `tela_capturar` devolve a imagem reduzida, e `tela_clicar`, `tela_arrastar`, `tela_rolar`, `tela_digitar` e `tela_tecla` pedem Permitir a cada ação. `iniciar_tarefa` libera de uma vez tela, comandos ou arquivos numa aba até `concluir_tarefa`, o prazo (15 min por padrão) ou Interromper; um clique do usuário na tela pausa a tarefa. Ver e controlar telas é uma opção à parte em Configurações > MCP, desligada por padrão.
- Vários murais abertos ao mesmo tempo, cada um na sua aba ("Mural 1", "Mural 2"), com taxa, telas e janela próprias. "Abrir no mural" escolhe entre um mural novo e um aberto com espaço, e fechar um mural desconecta só as telas dele. O cabeçalho mostra o consumo do mural e, com mais de um, o total.
- Arquivos soltos ou colados (Ctrl+V) na tela VNC de um servidor sem transferência de arquivos (RealVNC, x11vnc) vão pelo SFTP da mesma conexão, para a pasta aberta na coluna SFTP, com a fila e o progresso do SFTP. O destaque de soltar e o painel de arquivos dizem o destino.
- Chaves de host em lote: com "Chave de host nova" em "Perguntar", a revisão do "Executar em várias" oferece "Aceitar e gravar as chaves de host de máquinas nunca acessadas, só neste lote", sem mudar a configuração. A pergunta de chave ganha "Confiar nas N da fila" quando várias máquinas perguntam ao mesmo tempo, como ao abrir um grupo ou um mural. Cada chave aceita vai para o log, e uma chave diferente da gravada continua bloqueando.
- Executar em várias: "Escolher em" aceita vários grupos de uma vez, com filtro por nome e "Marcar todos". A lista mostra as conexões separadas por grupo, e uma máquina que está num grupo e num subgrupo marcados roda uma vez só. O menu do catálogo ganhou "Executar em várias…" para o catálogo inteiro, com todos os grupos marcados.
- Links `trinect://open?host=…`: um botão ou link em outro sistema abre a máquina numa aba do Trinect. Máquina do catálogo abre com as credenciais e os ajustes dela, ou vai para a aba já aberta; máquina fora do catálogo abre a conexão rápida preenchida, sem conectar. Link com senha, chave ou token é recusado. O instalador do Windows e o `.deb` registram o esquema. Formato e exemplos no guia.

### Alterado

- Uma tela VNC fora de vista (aba em segundo plano, coluna minimizada) deixa de pedir e decodificar quadros. A conexão continua conferida e reconecta como antes, e ao voltar a tela inteira é pedida de uma vez.
- Build de desenvolvimento: as dependências compilam sem informação de debug, e o `target/` cai de 9,8 GB para 7,1 GB. Todo bloco `unsafe` precisa de comentário `// SAFETY:`, conferido pelo clippy.
- O mural aceita até 12 telas (antes 9). Numa tela Full HD, as 12 ficam em 4 × 3 sem rolar.
- Nova conexão: o campo Host aceita `usuário@host:porta`, que vai para host, usuário e porta (porta 5900–5999 vai para o VNC), e Enter salva e conecta. Num grupo com credencial padrão, criar e abrir uma máquina pede só o IP e Enter.
- (+) da barra de abas: "Nova conexão…" fica fixo abaixo da lista que rola, sempre visível. ↓ depois da última conexão chega nele, e o atalho de nova conexão (Ctrl+N) abre o editor direto.
- "Onde fica o catálogo", no menu do catálogo, abre a pasta de configuração no gerenciador de arquivos em vez de só mostrar o caminho. Se a pasta não abrir, o aviso traz o erro e o caminho.
- SSH: "Chave de host nova" (Configurações > Conexão) passa a vir em "Aceitar e gravar". A chave de uma máquina nunca acessada é gravada sem pergunta, como o `StrictHostKeyChecking=accept-new` do OpenSSH; chave diferente da gravada continua bloqueando. Quem tem as preferências da 1.0 ou da 1.1 passa para "Aceitar e gravar" uma vez, ao abrir a 1.2.0; quem escolher "Perguntar" depois disso continua com "Perguntar". A chave RSA-AES do VNC continua sendo perguntada.
- Um Trinect por usuário. Abrir o app com ele já aberto, pelo ícone, pelo menu Iniciar ou por `trinect usuario@host`, traz a janela aberta para a frente, restaurando-a se estiver minimizada, e abre o endereço numa aba nova em vez de iniciar outro processo. Clicar num host no terminal também abre a conexão numa aba da mesma janela.
- Terminal: a saída de uma aba em segundo plano, ou de uma coluna minimizada, não redesenha mais a janela. A aba mostra tudo o que chegou quando volta a ficar visível, como o VNC já fazia.
- O app pede ao driver de vídeo que economize memória em vez de reservar blocos grandes para desempenho. No Windows com DirectX 12, ao abrir, a memória privada caiu de 388 MB para 250 MB e a memória de vídeo dedicada de 192 MB para 88 MB.
- A janela principal abre maximizada. Restaurada, volta a 1280 × 860.

### Corrigido

- No Windows, as pastas de edição e de arraste do SFTP que um Trinect encerrado à força deixava no `%TEMP%` são apagadas quando a próxima sessão SFTP abre, como já acontecia no Linux.
- Recebimento de arquivo pelo VNC: a gravação no disco sai da tarefa da sessão, e a fila entre a rede e o disco tem limite de 64 mensagens (2 MiB). Um disco lento não atrasa mais as atualizações da tela nem acumula o arquivo na memória.
- Verificar tudo e atualizar as imagens: uma máquina com tela que não responde à verificação de portas aparece no aviso do fim da rodada como "fora do ar na verificação", em vez de ficar sem imagem e sem explicação. Uma tela que não manda a primeira imagem a tempo ganha mais uma tentativa, e a falha do cofre ao ler a senha vai para o log da imagem.
- Executar em várias: com centenas de máquinas, a revisão listava todos os nomes numa frase só, que passava da janela e escondia a ordem, a confirmação e os botões. A frase passa a citar cinco máquinas e "e mais N", "Ver todas" mostra a lista por grupo com rolagem, e as etapas rolam dentro da altura da janela, com os botões sempre à vista.
- Windows: o app não abria em computadores cujo driver Vulkan falha ao ser carregado; só abria com a variável de ambiente `VK_ICD_FILENAMES=none`. O wgpu carregava o Vulkan antes do DirectX 12 e o preferia, e a falha do driver acontecia antes de o app tentar outro modo de desenho. No Windows o app passa a desenhar só por DirectX 12 e não carrega mais o Vulkan; a variável deixa de ser necessária. `WGPU_BACKEND=vulkan` volta ao Vulkan.

## [1.1.0] - 2026-12-10

### Adicionado

- VNC: enviar e receber arquivos com servidores UltraVNC e TightVNC 2. Painel de arquivos ao lado da tela (ícone de pasta na barra ou no menu "…"): pasta remota, subir, atualizar, clique num arquivo baixa para Downloads, "Enviar arquivos…", andamento e cancelar. Arquivos colados com `Ctrl+V` também vão e, no Windows, arquivos soltos do Explorer sobre a tela. Um nome que já existe na pasta remota ganha "(2)"; nada é substituído. Outros servidores (RealVNC, TigerVNC) não transferem arquivos pelo VNC, e o painel diz isso. (#156)
- SFTP (Windows): arrastar um arquivo da árvore para o Explorer, a Área de Trabalho ou outro programa. Ao passar da borda da janela o arquivo é baixado e, com o botão ainda pressionado, vira um arraste do Windows; soltar antes do fim do download cancela. (#64)
- Equipe: "Publicar para a equipe…", no menu do grupo, grava o grupo como arquivo da equipe num caminho local ou de rede, ou por SFTP numa máquina do catálogo. As senhas da credencial do grupo vão seladas com a senha da equipe (PBKDF2-HMAC-SHA256 com 600 000 rodadas, ChaCha20-Poly1305) e o arquivo vai assinado; o colega digita a senha da equipe uma vez e ela fica no cofre. (#159)
- Equipe: uma conexão da equipe pode ser ajustada neste computador (porta, usuário, serviços) sem virar cópia pessoal; o editor mostra "Ajustada localmente" e "Voltar ao da equipe". Ao entrar numa equipe, as conexões pessoais com o mesmo host podem ser removidas, levando favorito, imagem e layout para a da equipe.
- Equipe: grupo de equipe aceita "Credenciais padrão do grupo…", para usar uma credencial própria no lugar da que veio no arquivo. (#157)
- "Importar catálogo TOML…" soma ao catálogo atual um TOML do Trinect (o de "Exportar catálogo" ou o de uma equipe), por id ou por host no mesmo grupo, mantendo favoritos e último uso. (#162)
- SSH: preferência "Chave de host nova" em Configurações > Conexão. "Aceitar e gravar" grava a chave de uma máquina nunca acessada sem perguntar, como `StrictHostKeyChecking=accept-new` do OpenSSH; uma chave diferente da gravada continua bloqueada. Também por grupo, com `host_keys = "accept-new"` em `[folder_credential."Grupo"]`. (#165)
- Janela: minimizar, maximizar e fechar ficam na barra de abas, sem a barra de título do sistema; a parte vazia da barra move a janela e o duplo clique maximiza. (#155)
- Botão "Procurar…" nos campos de arquivo e pasta (chave SSH, certificado da CA do VNC, importar e exportar catálogo, temas e comandos, importar de outros programas), com a janela de seleção do sistema. (#169)
- SFTP: a fila de transferências vazia mostra o botão "Enviar arquivos…".

### Alterado

- Equipe: uma fonte só, o TOML do Trinect, lido de `http(s)://` ou de um caminho local ou de rede, e sincronizado ao abrir o app e por "Atualizar agora". Toda equipe é somente leitura no app. Credencial do grupo, pasta do SFTP do grupo e comandos salvos passam a vir no arquivo. (#158, #160)
- Equipe: as fontes `git`, planilha CSV, comando e lista CSV/JSON por endereço saem; equipes configuradas assim são removidas ao abrir o app. Equipes de pasta TOML continuam, como somente leitura.
- Exportar um tema abre "Salvar como" com o nome do tema, em vez de gravar direto na pasta pessoal.

### Corrigido

- Windows: o app não abria em computadores sem o Visual C++ Redistributable, porque dependia do `VCRUNTIME140.dll`. O runtime C passa a ir dentro do `trinect.exe`.
- A janela não abria, sem aviso, quando o wgpu escolhia uma placa de vídeo ou um driver que não conseguia usar. O app tenta agora outro modo de desenho: no Windows, o rasterizador por software do DirectX 12 (WARP), que funciona por Área de Trabalho Remota e com o driver de vídeo básico, e depois OpenGL 2 (glow). O log registra o modo usado, e se nenhum funcionar uma caixa de erro mostra o motivo e onde está o log.
- SFTP: recarregar depois que o servidor fechou o canal mostrava `SFTP: session closed` a cada clique; o canal é reaberto. (#166)
- Catálogo: "Verificar tudo e atualizar as imagens" diz por que uma tela ficou sem imagem (sem senha ou credencial, chave de host, login recusado, sem resposta a tempo). (#163)
- Configurações: rótulos de caixas de seleção e notas passavam da borda do painel. (#164)
- Lateral: uma contagem de 3 dígitos ou mais cobria o cadeado da pasta da equipe. (#161)

## [1.0.0] - 2026-12-09

Primeira versão estável. Pacotes: os mesmos da 0.0.1-beta, mais `SHA256SUMS.txt.sig`, a assinatura Ed25519 dos hashes que a atualização automática confere.

### Adicionado

- Sessões em janelas próprias, sem reconectar: segurar e arrastar a aba para fora da barra abre a janela onde ela foi solta (no Wayland, onde o compositor decidir); também pelo menu da aba e por `Ctrl+Shift+N`. Arrastar reordena as abas, junta janelas e devolve a aba à barra principal na posição solta, com marcador de inserção; `Esc` cancela. Duplo clique na aba de uma janela separada a devolve. Cada conexão lembra a posição e o tamanho da janela, e volta à tela principal se o monitor saiu. Fechar uma janela separada pergunta se as sessões voltam ou desconectam, e fechar a principal com janelas abertas pede confirmação.
- Mural numa janela própria, pelo menu da aba do mural ou arrastando-a para fora.
- Atualização automática: Configurações > Atualizações procura versões novas no GitHub (ao abrir, uma vez por dia, desligável; canal estável ou pré-lançamento) e mostra as novidades. A AppImage é trocada e o instalador do Windows roda; o `.deb` é baixado e conferido, com o comando do `apt`. Cada pacote só é usado com a assinatura Ed25519 de `SHA256SUMS.txt` conferida pela chave embutida no app e o SHA-256 listado.
- Catálogo de equipe lido de uma lista CSV ou JSON num endereço HTTPS, da saída de um comando ou script, ou de uma planilha CSV; atualizar uma dessas fontes mostra antes o que entra, muda e sai do catálogo.
- VNC: autenticação Apple Remote Desktop (tipo 30), com que o Compartilhamento de Tela do macOS recebe usuário e senha da conta, e login MS-Logon II do UltraVNC (tipo 113).
- VNC: o app lembra que um servidor usa RSA-AES e recusa uma conexão seguinte com segurança mais fraca.
- Sessão: resumo da máquina ao conectar (nome, tempo ligada, disco); "Só ver" como padrão de um grupo; largura das colunas lembrada por conexão.
- Terminal: variáveis nos comandos salvos; cliques do mouse repassados a programas remotos (htop, mc, vim).
- SFTP: a árvore segue o `cd` de um shell sem OSC 7 (o bash do Debian e do Ubuntu) pela pasta do shell em `/proc` do servidor.
- SFTP: filtro de arquivos na pasta aberta; nome do dono e do grupo no lugar de uid e gid; datas no fuso local, com a hora UTC na dica da linha; "Ver" e "Acompanhar log" no menu de um arquivo.
- SFTP: "Abrir esta pasta ao conectar", no menu de uma pasta, guarda na conexão ou no grupo a pasta onde a árvore abre e a ordem em que está; as sessões com pasta guardada não seguem o terminal ao abrir.
- Várias máquinas: "Baixar arquivo" traz o mesmo caminho de cada máquina, expandido pelo shell do servidor (o log do dia com `$(date +%F)`), para `<pasta>/<grupo>/<nome>/`, com o andamento por máquina, as falhas listadas e o SHA-256 de cada arquivo.
- Catálogo: busca no catálogo inteiro, com aviso dos resultados em outros grupos; "Verificar estado do grupo" inclui os subgrupos e "Verificar agora" guarda a imagem da tela no card; "Abrir todas" confirma a contagem e abre em lotes; encaminhamentos de porta definidos no grupo.
- Mural: marcar e desmarcar todas as telas, faixa com Shift+clique e filtro na janela de abrir.
- SSH: chave de host já presente no `~/.ssh/known_hosts` do sistema é reconhecida.
- Senhas guardadas sem Secret Service, num cofre local cifrado com senha mestra, quando a sessão não tem um.
- Guia "Como usar" em português (`docs/como-usar.md`) e inglês (`docs/how-to-use.md`), aberto também pela folha de atalhos (F1); README em inglês (`README.en.md`) e, no README, como atualizar, desinstalar e resolver os problemas comuns.
- Pacotes: avisos de licença das dependências e das fontes, metainfo AppStream e nome do app no `.desktop`.

### Alterado

- A verificação periódica do estado das máquinas saiu: o estado é testado quando se pede ("Verificar tudo" ou por grupo), com confirmação.
- Conexões de um grupo ordenadas por nome e endereço de forma natural (192.0.2.9 antes de 192.0.2.10).
- `rust-version` 1.95, a que o `egui` 0.37 exige.
- Log em arquivo com rotação (`trinect.log` e as cinco execuções anteriores) e `RUST_LOG` respeitado.

### Corrigido

- VNC: um clique rápido, com o botão apertado e solto no mesmo quadro (um toque de touchpad, ou a interface desenhando devagar), não chegava ao servidor. Cada botão vai agora na ordem dos eventos.
- VNC: servidor com dados malformados não derruba mais o app (retângulo de largura zero, tela ou cursor gigantes, área acima de 8192 px, zlib sem teto, texto copiado acima de 1 MB); o handshake passa por fuzzing semanal.
- VNC: reconexão com prazo que cresce em link lento e que volta depois do reinício da máquina; mensagens de erro traduzidas e sem bytes crus.
- VNC: o cursor não some mais sobre telas que escondem o próprio (self-checkouts e quiosques de toque mandam um cursor vazio ou transparente); nesse caso fica o cursor local.
- Sessão: abas VNC em segundo plano e colunas minimizadas não repintam a janela; o mural reduz as telas fora da thread da interface.
- Catálogo: catálogo ou preferências ilegíveis são guardados à parte em vez de apagados; duas janelas do app não gravam uma por cima da outra; gravação com `fsync` antes do `rename`; `Ctrl+Z` não desfaz edições feitas depois; importar um TOML pergunta antes de substituir e pode ser desfeito.
- Catálogo: CSV do Excel mantém os acentos e campos entre aspas com quebra de linha; exportar não sobrescreve um arquivo existente e entende `~`; a Grade decodifica as imagens fora da thread da interface.
- Equipe: `local.toml` ilegível, pasta compartilhada fora do ar e duas pessoas sincronizando ao mesmo tempo não apagam conexões; uma edição feita durante a sincronização é mantida.
- SSH: chaves do agente não esgotam as tentativas antes da senha; arquivo de chave ausente não impede o login por senha; encaminhamentos de porta voltam quando a conexão é refeita.
- SFTP: tirar da lista uma transferência que falhou ou foi cancelada apaga o `.part` que ela deixou, local ou no servidor; fechar a sessão avisa dos que ficam.
- SFTP: fechar a sessão avisa dos arquivos abertos no editor local e copia para a pasta de downloads o que foi salvo e não enviado; o reenvio do editor grava num arquivo temporário e troca no fim, sem truncar o remoto.
- SFTP: dois downloads com o mesmo nome não se sobrescrevem; ampliar a coluna mantém a rolagem; o menu de um arquivo mostra o nome com a grafia original.
- SFTP: numa sessão Wayland, a fila vazia deixa de sugerir arrastar arquivos, que não chegam à janela, e explica como enviar.
- Terminal: fundos ANSI legíveis no tema escuro; o log da sessão avisa quando para de gravar; comandos salvos vazios saem da lista.
- Executar em várias: fechar a janela durante a execução pede confirmação; o tempo limite não corre enquanto a chave de host é perguntada; a saída tem limite e a parcial fica quando a máquina estoura o tempo.
- Interface: letras não se perdem nem vão para o campo anterior ao digitar rápido e clicar em outro campo.
- `.deb`: depende de `libxkbcommon-x11-0`, que o app carrega no X11; numa instalação mínima de Debian 12 ou Ubuntu 22.04 ele fechava ao abrir. Recomenda também o cofre de senhas (`gnome-keyring` ou `kwalletmanager`) e o `mesa-vulkan-drivers`.

### Segurança

- VNC: VeNCrypt TLS sem certificado verificado não aparece mais como cifrado nem recebe a senha; VeNCrypt X509 pede a CA; sem CA, o RSA-AES é escolhido antes da segurança None; a chave RSA do servidor é conferida no `known_hosts`.
- SFTP: nome de arquivo remoto não escapa da pasta de download; a retomada só aproveita um `.part` escrito pelo próprio download; "Abrir no editor local" abre scripts e programas (`.bat`, `.exe`, `.desktop` e outros) no editor de texto em vez de executá-los; as cópias do editor ficam numa pasta só do usuário (0700), não num caminho previsível do `/tmp`.
- Terminal: nome de arquivo com caractere de controle não executa comando ao ser arrastado; link OSC 8 só abre endereços web (`http`, `https`, `ftp`).
- Executar em várias: a senha do `sudo` só responde ao prompt marcado pelo próprio app (`SUDO_PROMPT`), uma vez; o aviso de comando perigoso reconhece caminho absoluto e crase.
- Conexão: senha guardada no pedido de login passa à frente da senha SSH do grupo.

## [0.0.1-beta] - 2026-12-03

Primeira versão pública. Pacotes: `.deb`, AppImage e `.tar.gz` para Linux x86_64 (glibc 2.35 ou mais nova); `.zip` portátil e instalador para Windows x86_64. `SHA256SUMS.txt` traz o hash de cada arquivo.

### Adicionado

- Catálogo de conexões com grupos aninhados, tags, cores, favoritos e busca por palavras no nome, host, grupo ou tag; vistas Lista e Grade, esta com a última imagem de cada conexão VNC.
- Credenciais por grupo herdadas pelas conexões do grupo.
- Catálogo de equipe somente leitura, lido de uma pasta ou de um repositório `git`.
- Importação de `~/.ssh/config`, Remmina, mRemoteNG, PuTTY, MobaXterm e CSV, e cadastro em lote. Exportação do catálogo sem senhas.
- Sessão com uma coluna por serviço (SFTP, terminal SSH, VNC), em abas, cada coluna minimizável; abre com os serviços que respondem na máquina e diz por que um serviço falta.
- Terminal SSH com abas, comandos salvos e links de host que abrem uma conexão rápida.
- SSH por host de salto (jump) e redirecionamento de portas.
- SFTP em árvore que segue o `cd` do terminal (OSC 7): baixar, enviar, renomear, permissões, dono, excluir, abrir no programa do sistema com reenvio a cada salvamento, arrastar do gerenciador de arquivos (X11) e para o terminal. Transferências retomam do byte onde pararam.
- VNC com RFB 3.3, 3.7 e 3.8; autenticação None, VNC, VeNCrypt com certificado X509 e RSA-AES do RealVNC (tipos 5, 6, 129 e 130); codificações Raw, CopyRect, Hextile, ZRLE e Tight; cursor remoto, área de transferência, reconexão automática, modo só visualização e escolha de um monitor remoto (ExtendedDesktopSize).
- VNC direto ou pelo túnel da conexão SSH.
- Captura de teclado com atalhos do sistema; o Ctrl direito (configurável) solta o teclado.
- Mural com até 9 telas VNC ao vivo, só para olhar, de 0,5 a 5 quadros/s.
- Execução de um comando em várias máquinas de uma vez.
- Verificação das portas de cada conexão à mão ou, se ligada nas configurações, periódica.
- Chaves de host aceitas no primeiro uso, num `known_hosts` próprio, para SSH e para a chave RSA-AES do VNC; chave desconhecida ou alterada abre um diálogo antes de conectar.
- Senhas no cofre do sistema: Secret Service no Linux, Credential Manager no Windows.
- Conexão rápida pela linha de comando: `trinect host:N`, `trinect --ssh USUÁRIO host`, `trinect --version`.
- Configurações em janela própria: idioma, temas do app e do terminal (editáveis, exportáveis em TOML), atalhos com detecção de conflito, qualidade do VNC e do mural, layout padrão da sessão.
- Interface em português do Brasil e inglês.
- Migração dos dados do ShellView, nome anterior do app: pastas de configuração, cache e dados, senhas do cofre e temas.

### Limitações conhecidas

Listadas no [README.md da 0.0.1-beta](https://github.com/lucaswotta/trinect/blob/v0.0.1-beta/README.md#limitações).

[Não lançado]: https://github.com/lucaswotta/trinect/compare/v1.2.0...HEAD
[1.2.0]: https://github.com/lucaswotta/trinect/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/lucaswotta/trinect/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/lucaswotta/trinect/compare/v0.0.1-beta...v1.0.0
[0.0.1-beta]: https://github.com/lucaswotta/trinect/releases/tag/v0.0.1-beta
