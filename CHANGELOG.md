# Changelog

Mudanças do Trinect por versão, no formato de [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/). As versões seguem [SemVer](https://semver.org/lang/pt-BR/).

## [Não lançado]

### Adicionado

- VNC: autenticação Apple Remote Desktop (tipo 30), com que o Compartilhamento de Tela do macOS recebe usuário e senha da conta.
- SFTP: a árvore segue o `cd` de um shell sem OSC 7 (o bash do Debian e do Ubuntu) pela pasta do shell em `/proc` do servidor.
- SFTP: datas no fuso local, com a hora UTC na dica da linha.
- Várias máquinas: "Baixar arquivo" traz o mesmo caminho de cada máquina, expandido pelo shell do servidor (o log do dia com `$(date +%F)`), para `<pasta>/<grupo>/<nome>/`, com o andamento por máquina, as falhas listadas e o SHA-256 de cada arquivo.
- Sessões em janelas próprias, sem reconectar: segurar e arrastar a aba para fora da barra abre a janela onde ela foi solta (no Wayland, onde o compositor decidir); também pelo menu da aba e por `Ctrl+Shift+N`. Arrastar reordena as abas, junta janelas e devolve a aba à barra principal na posição solta, com marcador de inserção; `Esc` cancela. Duplo clique na aba de uma janela separada a devolve. Cada conexão lembra a posição e o tamanho da janela, e volta à tela principal se o monitor saiu. Fechar uma janela separada pergunta se as sessões voltam ou desconectam, e fechar a principal com janelas abertas pede confirmação.
- Mural numa janela própria, pelo menu da aba do mural ou arrastando-a para fora.
- Atualização automática: Configurações > Atualizações procura versões novas no GitHub (ao abrir, uma vez por dia, desligável; canal estável ou pré-lançamento) e mostra as novidades. A AppImage é trocada e o instalador do Windows roda; o `.deb` é baixado e conferido, com o comando do `apt`. Cada pacote só é usado com a assinatura Ed25519 de `SHA256SUMS.txt` conferida pela chave embutida no app e o SHA-256 listado.
- Catálogo de equipe lido de uma lista CSV ou JSON num endereço HTTPS ou da saída de um comando ou script, além da planilha CSV; atualizar uma dessas fontes mostra antes o que entra, muda e sai do catálogo.
- Guia "Como usar" em português (`docs/como-usar.md`) e inglês (`docs/how-to-use.md`), aberto também pela folha de atalhos (F1); README em inglês (`README.en.md`) e, no README, como atualizar, desinstalar e resolver os problemas comuns.
- SFTP: "Abrir esta pasta ao conectar", no menu de uma pasta, guarda na conexão ou no grupo a pasta onde a árvore abre e a ordem em que está; as sessões com pasta guardada não seguem o terminal ao abrir.

### Corrigido

- VNC: um clique rápido, com o botão apertado e solto no mesmo quadro (um toque de touchpad, ou a interface desenhando devagar), não chegava ao servidor. Cada botão vai agora na ordem dos eventos.
- `.deb`: depende de `libxkbcommon-x11-0`, que o app carrega no X11; numa instalação mínima de Debian 12 ou Ubuntu 22.04 ele fechava ao abrir com "Library libxkbcommon-x11.so could not be loaded". Recomenda também o cofre de senhas (`gnome-keyring` ou `kwalletmanager`) e o `mesa-vulkan-drivers`.
- SFTP: tirar da lista uma transferência que falhou ou foi cancelada apaga o `.part` que ela deixou, local ou no servidor; fechar a sessão avisa dos que ficam.
- SFTP: fechar a sessão avisa dos arquivos abertos no editor local e copia para a pasta de downloads o que foi salvo e não enviado.
- SFTP: ampliar a coluna mantém a rolagem da árvore.
- SFTP: o menu de um arquivo mostra o nome com a grafia original, sem maiúsculas.
- SFTP: numa sessão Wayland, a fila vazia deixa de sugerir arrastar arquivos, que não chegam à janela, e explica como enviar.
- VNC: o cursor não some mais sobre telas que escondem o próprio (self-checkouts e quiosques de toque mandam um cursor vazio ou transparente); nesse caso fica o cursor local.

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

Listadas em [README.md](README.md#limitações).

[Não lançado]: https://github.com/lucaswotta/trinect/compare/v0.0.1-beta...HEAD
[0.0.1-beta]: https://github.com/lucaswotta/trinect/releases/tag/v0.0.1-beta
