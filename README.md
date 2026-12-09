<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo-dark.svg">
    <img src="docs/media/logo-light.svg" alt="trinect" height="64">
  </picture>
</p>

<p align="center">
  Seu acesso remoto que junta VNC, SSH e SFTP numa mesma janela.<br>
  Escrito em Rust, para Linux e Windows.
</p>

<p align="center">
  <a href="https://github.com/lucaswotta/trinect/releases"><img alt="Release" src="https://img.shields.io/github/v/release/lucaswotta/trinect?include_prereleases&label=vers%C3%A3o&color=3fb5a8"></a>
  <a href="https://github.com/lucaswotta/trinect/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/lucaswotta/trinect/ci.yml?branch=main&label=CI"></a>
  <img alt="Linux e Windows" src="https://img.shields.io/badge/Linux%20%7C%20Windows-x86__64-444">
  <a href="#licença"><img alt="Licença" src="https://img.shields.io/badge/licen%C3%A7a-MIT%20%2F%20Apache--2.0-444"></a>
</p>

<p align="center">
  <a href="https://github.com/lucaswotta/trinect/releases">Baixar</a> ·
  <a href="#recursos">Recursos</a> ·
  <a href="#instalação">Instalação</a> ·
  <a href="#uso">Uso</a> ·
  <a href="docs/como-usar.md">Como usar</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="README.en.md">English</a>
</p>

<p align="center">
  <img src="docs/media/demo.gif" alt="Busca no catálogo, abertura da sessão e um comando no terminal" width="900">
</p>

Quem administra máquinas remotas costuma abrir três programas para o mesmo host: um visualizador VNC, um terminal SSH e um cliente SFTP, cada um com o seu cadastro, as suas senhas e a sua conexão. No Trinect, cada conexão do catálogo marca os serviços que usa, e a sessão abre os três lado a lado. SFTP e terminal compartilham a mesma conexão SSH, e o VNC passa pelo túnel dela.

> Problemas e pedidos vão em [Issues](https://github.com/lucaswotta/trinect/issues).

## Recursos

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/media/sessao.png" alt="Sessão com SFTP, VNC e SSH lado a lado">
      <p><b>Sessão em colunas.</b> SFTP, tela remota e terminal da mesma máquina, cada coluna minimizável. A árvore SFTP segue o <code>cd</code> do terminal.</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/media/catalogo.png" alt="Catálogo em grade com a última imagem de cada máquina">
      <p><b>Catálogo.</b> Grupos aninhados, tags, cores, favoritos e busca por palavras. A vista Grade mostra a última imagem de cada máquina e se ela está no ar.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/media/mural.png" alt="Mural com seis telas VNC ao vivo">
      <p><b>Mural.</b> Até 9 telas VNC ao vivo, só para olhar, de 0,5 a 5 quadros/s. Fechar o mural desconecta todas.</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/media/executar-em-varias.png" alt="Resultado de um comando executado em seis máquinas">
      <p><b>Executar em várias.</b> Um comando em várias máquinas, em série ou em paralelo, com revisão antes e saída de cada uma depois. <code>sudo</code>, <code>rm</code> e <code>reboot</code> pedem confirmação.</p>
    </td>
  </tr>
</table>

Também:

- **VNC**: RFB 3.3, 3.7 e 3.8; autenticação None, VNC, VeNCrypt com certificado X509 e RSA-AES do RealVNC; codificações Raw, CopyRect, Hextile, ZRLE e Tight; área de transferência, cursor remoto, modo só visualização e escolha de um monitor remoto.
- **SSH**: terminal com abas e comandos salvos, host de salto (ProxyJump) e redirecionamento de portas.
- **SFTP**: baixar, enviar, renomear, permissões e dono; abrir no programa do sistema com reenvio a cada salvamento; transferências que retomam do byte onde pararam.
- **Credenciais por grupo**: as conexões herdam usuário e senha do grupo.
- **Importação** de `~/.ssh/config`, Remmina, mRemoteNG, PuTTY, MobaXterm e CSV. Catálogo de equipe lido de uma pasta, de um repositório `git` ou, somente leitura e com prévia das mudanças, de uma planilha CSV, de uma lista CSV ou JSON num endereço HTTPS ou da saída de um comando.
- **Teclado capturado** na tela remota, com Alt+Tab e Super; o Ctrl direito (configurável) solta o teclado.
- **Temas** do app e do terminal, editáveis e exportáveis em TOML. Interface em português do Brasil e inglês.

## Segurança

- Senhas ficam no cofre do sistema (Secret Service no Linux, Credential Manager no Windows), nunca no `catalog.toml` nem na linha de comando.
- Chaves de host são aceitas no primeiro uso e conferidas nas conexões seguintes, num `known_hosts` próprio. Vale para o SSH e para a chave RSA-AES do servidor VNC; chave desconhecida ou alterada abre um diálogo antes de qualquer senha ser enviada.
- Por padrão o VNC vai pelo túnel SSH. Sem o túnel, o tráfego só é criptografado com VeNCrypt X509 ou RSA-AES, e a barra da sessão indica quando a conexão está criptografada.

Falhas de segurança são relatadas em privado, como descreve o [SECURITY.md](SECURITY.md). Para compilar, testar e propor mudanças, veja o [CONTRIBUTING.md](CONTRIBUTING.md).

## Instalação

Cada versão publicada em [Releases](https://github.com/lucaswotta/trinect/releases) traz:

| Arquivo | Uso |
|---------|-----|
| `trinect_<versão>_amd64.deb` | Debian e Ubuntu: `sudo apt install ./trinect_<versão>_amd64.deb` |
| `trinect-<versão>-x86_64.AppImage` | Outras distribuições Linux: `chmod +x` e executar |
| `trinect-<versão>-linux-x86_64.tar.gz` | Binário avulso para Linux, com o `.desktop` e o ícone |
| `trinect-<versão>-windows-x86_64-setup.exe` | Instalador para Windows, sem pedir administrador |
| `trinect-<versão>-windows-x86_64.zip` | Windows portátil |
| `SHA256SUMS.txt` | Hash de cada arquivo: `sha256sum -c SHA256SUMS.txt --ignore-missing` |
| `SHA256SUMS.txt.sig` | Assinatura Ed25519 dos hashes, conferida pela atualização do app |

Os pacotes Linux pedem glibc 2.35 ou mais nova (Ubuntu 22.04, Debian 12). Para guardar senhas no Linux, a sessão precisa de um serviço Secret Service (GNOME Keyring ou KWallet) ou do cofre local do app, cifrado com uma senha mestra.

O instalador e o executável do Windows não são assinados: o SmartScreen avisa na primeira execução ("Mais informações", depois "Executar assim mesmo").

### Atualizar

Configurações > Atualizações procura versões novas no GitHub (ao abrir, uma vez por dia, desligável). A AppImage é trocada e o instalador do Windows roda; o `.deb` é baixado e conferido, e o comando do `apt` o instala. À mão: o `.deb` novo por cima com `sudo apt install ./trinect_<versão>_amd64.deb`, a AppImage trocando o arquivo, o instalador do Windows por cima do anterior, e o `.tar.gz` ou o `.zip` substituindo a pasta. Catálogo, senhas e preferências ficam.

### Desinstalar

- `.deb`: `sudo apt remove trinect`.
- AppImage, `.tar.gz` e `.zip`: apagar o arquivo ou a pasta.
- Windows: "Trinect" em Configurações > Aplicativos > Aplicativos instalados.

Os dados do usuário ficam para uma reinstalação: a pasta de configuração, o cache e os segredos no cofre do sistema, sob o serviço `trinect` (ver [Onde ficam os dados](#onde-ficam-os-dados)). Para apagar tudo, remova as pastas e os segredos do serviço `trinect` no Seahorse, no KWalletManager ou no Gerenciador de Credenciais do Windows.

### Problemas comuns

- **Senhas não são guardadas no Linux**: a sessão não tem Secret Service. Instale e inicie o GNOME Keyring (`gnome-keyring`) ou o KWallet, ou crie o cofre local em Configurações > Conexão > Cofre local de senhas.
- **AppImage não abre** ("FUSE"): a distribuição não tem `libfuse2`. Instale-a ou rode `./trinect-<versão>-x86_64.AppImage --appimage-extract-and-run`.
- **Alt+Tab e Super não chegam à tela remota no GNOME Wayland**: aceite a permissão que o GNOME pede na primeira captura do teclado.
- **SmartScreen bloqueia no Windows**: "Mais informações", depois "Executar assim mesmo"; o executável não é assinado.
- **Janela preta ou sem aceleração**: o app desenha com Vulkan ou OpenGL; instale os drivers Mesa (`mesa-vulkan-drivers`, `libgl1-mesa-dri`).

### Compilar

Requer Rust 1.95 ou mais novo e, no Linux, as bibliotecas de desenvolvimento de Wayland, X11 e OpenGL (`libwayland-dev`, `libxkbcommon-dev`, `libgl-dev` no Debian).

```bash
cargo build --release
```

O binário fica em `target/release/trinect`.

## Uso

O passo a passo, da primeira conexão ao catálogo de equipe, está em [docs/como-usar.md](docs/como-usar.md). Sem argumento, o app abre o catálogo de conexões: grupos à esquerda, conexões à direita e busca no topo, que exige cada palavra digitada no nome, host, grupo ou tag ("norte 02" acha a estacao-02 do grupo Filial Norte). Duplo clique ou Enter abre a conexão; o botão direito edita, duplica, move ou exclui. O botão direito num grupo abre todas as conexões, o mural, a execução em várias máquinas e as credenciais padrão do grupo.

<p align="center">
  <img src="docs/media/menu-grupo.png" alt="Menu de contexto de um grupo" width="420">
</p>

Conexão rápida, sem salvar nada:

```bash
trinect 192.0.2.5:1
trinect --ssh root 192.0.2.5
```

O endereço aceita `host` (display 0, porta 5900), `host:N` (display N, ou porta N quando N >= 100) e `host::PORTA`. Com `--ssh USUÁRIO` o VNC vai pelo túnel SSH; as senhas são pedidas na janela.

Na tela remota, clique para enviar teclado e mouse; o Ctrl direito libera o teclado (configurável: Ctrl direito, F9 a F12 ou Pause). Quando o servidor informa mais de um monitor, a barra da sessão ganha um seletor de monitor.

Na coluna SFTP, o botão direito num item baixa, renomeia, muda permissões e dono, copia o caminho ou exclui; duplo clique numa pasta a torna raiz, e num arquivo o abre no programa do sistema. Arquivos soltos na coluna vindos do gerenciador de arquivos vão para a pasta selecionada; um item arrastado da árvore para o terminal cola o caminho completo.

### Onde ficam os dados

| Arquivo | Conteúdo |
|---------|----------|
| `catalog.toml` | Conexões e grupos, sem senhas |
| `preferences.toml` | Idioma, temas, atalhos, qualidade do VNC e do mural, reconexão, caminhos do SSH |
| `known_hosts` | Chaves de host aceitas, separadas das do `ssh` do sistema |
| `teams/<id>/` | Cópia local e base de sincronização de cada catálogo de equipe |

Em `~/.config/trinect` no Linux e em `%APPDATA%\trinect` no Windows. A última imagem de cada tela, mostrada na grade, fica no cache: `~/.cache/trinect/screens` no Linux e `%LOCALAPPDATA%\trinect\screens` no Windows. "Exportar catálogo…", no menu "…" do catálogo, grava o catálogo sem senhas em outro arquivo. Quem usava o ShellView, nome anterior do app, tem conexões, senhas e temas copiados na primeira abertura.

O log fica em `~/.cache/trinect/logs` no Linux e em `%LOCALAPPDATA%\trinect\logs` no Windows: `trinect.log` é a execução atual e `trinect.1.log` a `trinect.5.log` são as cinco anteriores. Um travamento grava ali a mensagem e o backtrace. O nível padrão registra avisos; a opção "Log detalhado das conexões", em Configurações > Sobre > Diagnóstico, ou `RUST_LOG=debug trinect` registra cada passo das conexões. A opção vale a partir da próxima abertura, e `RUST_LOG` prevalece sobre ela. Configurações > Sobre > Diagnóstico abre a pasta.

## Estrutura

| Crate | Conteúdo |
|-------|----------|
| `trinect-rfb` | Cliente RFB assíncrono (Tokio), sem dependência de interface |
| `trinect-ssh` | Cliente SSH sobre `russh`: autenticação, `known_hosts` próprio, túnel, shell e SFTP com fila de transferências |
| `trinect` | Aplicativo `egui` |

Para testar um servidor VNC sem abrir a janela:

```bash
cargo run -p trinect-rfb --example probe -- 192.0.2.5:5901 SENHA
```

## Limitações

- Arrastar da árvore SFTP para o gerenciador de arquivos não existe: o `winit` não inicia arrasto para fora da janela. "Baixar" grava na pasta de downloads, "Baixar para…" pergunta a pasta, e "Abrir pasta" na fila mostra o arquivo baixado.
- Soltar arquivos do gerenciador na coluna SFTP funciona no X11 e não numa sessão Wayland; no Wayland, use "Enviar arquivos para esta pasta…" ou rode com `WAYLAND_DISPLAY` vazio para abrir pelo XWayland. A fila vazia explica o mesmo numa sessão Wayland. No Windows, soltar arquivos não foi verificado.
- `chown` usa números de usuário e grupo: o SFTP versão 3 não leva nomes.
- Um arquivo aberto no editor local deixa de ser reenviado quando a sessão fecha; o que foi salvo e não enviado é copiado para a pasta de downloads.
- Sem Secret Service na sessão, as senhas só são guardadas no cofre local com senha mestra (Configurações > Conexão > Cofre local de senhas); sem ele, a conexão é tentada sem elas.
- VeNCrypt sem certificado (TLSNone, TLSVnc, TLSPlain) não é suportado.
- RSA-AES em duas etapas do RealVNC (tipos 13 e 133) não é suportado.
- No GNOME Wayland, capturar Alt+Tab e Super pede permissão na primeira vez.
- O mural guarda cada tela inteira em memória (9 telas de 1920x1080 somam cerca de 75 MB): o VNC manda só os pedaços que mudam, e montar o quadro seguinte pede a tela anterior completa.
- A atualização automática troca a AppImage e roda o instalador do Windows; o `.deb` é baixado e conferido, e o comando do `apt` instala. O `.tar.gz` e o `.zip` portátil se atualizam pela página da versão.
- No X11 com o IBus (`XMODIFIERS=@im=ibus`), digitar muito rápido pode trocar a ordem de letras ou perder um acento: o XIM entrega as teclas fora de ordem. Quem não usa IME de idioma asiático pode abrir o app com `XMODIFIERS=` vazio; numa sessão Wayland o problema não existe.

O escopo completo está em [docs/VISAO.md](docs/VISAO.md) e as fases em [docs/ROADMAP.md](docs/ROADMAP.md).

## Licença

MIT ou Apache-2.0, à escolha de quem usa.
