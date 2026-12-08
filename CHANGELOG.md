# Changelog

Mudanças do Trinect por versão, no formato de [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/). As versões seguem [SemVer](https://semver.org/lang/pt-BR/).

## [Não lançado]

### Adicionado

- VNC: autenticação Apple Remote Desktop (tipo 30), com que o Compartilhamento de Tela do macOS recebe usuário e senha da conta.

### Corrigido

- VNC: o cursor não some mais sobre telas que escondem o próprio (self-checkouts e quiosques de toque mandam um cursor vazio ou transparente); nesse caso fica o cursor local.

### Planejado

- 0.0.2: atualização automática com pacotes assinados.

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
