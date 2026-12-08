# Visão do Trinect

Trinect é um cliente de acesso remoto em Rust que junta VNC, SSH e SFTP para o mesmo host numa única janela, para Linux e Windows.

## Problema

Quem dá suporte a muitas máquinas Linux (estações de trabalho, quiosques, servidores com interface gráfica) alterna entre um visualizador VNC, um terminal SSH e um cliente SFTP, digitando o mesmo endereço e a mesma credencial três vezes. O VNC trafega sem criptografia na rede local e cai sem reconectar.

## Sessão

Uma conexão do catálogo tem um host e de um a três serviços, escolhidos no cadastro: SFTP, VNC e SSH, cada um com porta e credencial próprias. A sessão abre em três colunas, cada uma minimizável:

```
┌────────────┬──────────────────────────┬────────────────┐
│ SFTP       │ VNC                      │ SSH            │
│ árvore de  │ tela remota              │ abas de        │
│ pastas     │                          │ terminal       │
└────────────┴──────────────────────────┴────────────────┘
```

SFTP, terminais e o túnel do VNC compartilham uma única conexão SSH.

Quando a largura não comporta as colunas visíveis lado a lado com o mínimo útil de cada uma (SFTP 260 px, VNC 480 px, SSH 320 px), elas empilham de cima para baixo, na mesma ordem, cada uma com a largura toda, e a sessão rola. A troca é só pela largura, com folga de 48 px para não piscar. As larguras seguem um layout padrão global; uma conexão só guarda layout próprio quando o usuário fixa.

## Decisões

| Tema | Decisão |
|------|---------|
| Licença | MIT OR Apache-2.0 |
| Plataformas | Linux e Windows |
| Interface | `egui`/`eframe`, binário único |
| Idioma | pt-BR por padrão, inglês como opção |
| VNC | RFB 3.3, 3.7 e 3.8; autenticação None, VNC, VeNCrypt com certificado (X509None, X509Vnc, X509Plain) RSA-AES (tipos 5, 6, 129 e 130) e MS-Logon II do UltraVNC (tipo 113, só por túnel SSH) e Apple Remote Desktop do macOS (tipo 30, usuário e senha); codificações Raw, CopyRect, Hextile, ZRLE, Tight; pseudo-codificações DesktopSize, ExtendedDesktopSize e Cursor |
| RealVNC | RA2 e RA2-256 do RealVNC Server pela descrição pública "RSA-AES" do rfbproto, com usuário e senha; as variantes em duas etapas (13 e 133) ficam de fora por não terem formato publicado |
| VeNCrypt anônimo | TLSNone, TLSVnc e TLSPlain ficam de fora: exigem Diffie-Hellman anônimo, que o `rustls` não implementa, e OpenSSL complicaria o build no Windows. Nesses servidores a criptografia vem do túnel SSH |
| Túnel | VNC pelo túnel SSH quando a conexão tem SSH; opção por conexão, ligada por padrão |
| SSH | `russh`; senha, chave (ed25519, RSA, ECDSA) e agent do sistema |
| Chave de host | Pergunta na primeira conexão; recusa se mudar |
| Terminal | `alacritty_terminal`; abas na coluna, busca no histórico, links e IPs clicáveis, log em arquivo, fonte e histórico configuráveis |
| SFTP | Fila com progresso, retomada, arrastar de e para o gerenciador de arquivos, `chmod` e `chown` |
| Integrações | SFTP segue o `cd` do terminal (OSC 7 ou `/proc`), arrastar arquivo para o terminal cola o caminho, editar arquivo remoto no editor local, área de transferência sincronizada |
| Várias máquinas | Grade com a última imagem de cada tela, guardada ao fechar a sessão, sem abrir conexão; mural com várias telas ao vivo só quando o usuário escolhe, com taxa e qualidade ajustáveis |
| Escala | Ajustar à coluna mantendo proporção; atalho para 1:1; seletor de monitor remoto |
| Teclado | Captura total na tela VNC; tecla que libera configurável, Ctrl direito por padrão (F8 fica livre porque aplicativos em tela cheia costumam usá-lo); todos os atalhos editáveis, com aviso de conflito e de tecla reservada |
| Catálogo | Pastas com cor RGB, tags e busca; arquivo TOML sem segredos; exportar e importar; cadastro em lote por faixa de IPs |
| Credenciais | Cofre do sistema: Secret Service no Linux, Credential Manager no Windows |
| Estado das máquinas | Só quando o usuário pede ("Verificar tudo" ou por grupo), até 8 testes ao mesmo tempo; cada teste só abre e fecha uma conexão TCP na porta de cada serviço, pelo salto quando houver |
| Visual | Temas Escuro, Claro, Nord, Alto contraste (texto a 7:1) e Dracula; temas personalizados com editor e verificação de contraste; tema do terminal com 16 cores ANSI |
| Distribuição | GitHub Releases: AppImage, `.deb`, instalador Windows |
| Atualização | Consulta o GitHub Releases (ligada por padrão, pode desligar), canal estável ou pré-lançamento; no AppImage e no Windows baixa e instala só com a assinatura conferida; o `.deb` mostra o comando do gerenciador de pacotes |
| Privacidade | Sem telemetria. Por conta própria, só a verificação de atualização acessa a rede; o teste de porta do estado das máquinas roda só quando o usuário pede |
| Importação de outros apps | Remmina, mRemoteNG, PuTTY, MobaXterm e CSV, com prévia, duplicatas por host e porta e desfazer; RDP, Telnet e serial ficam de fora |

## Metas mensuráveis

- Reconectar em menos de 2 s depois de a rede voltar.
- Latência de entrada igual ou menor que a do VNC Viewer na mesma máquina e rede.
- Menos de 100 MB de memória com uma sessão de três colunas aberta.

## Limitações conhecidas

- VeNCrypt sem certificado (TLSNone, TLSVnc, TLSPlain) não é suportado; o cliente cai para None ou VNC auth, ou usa o túnel SSH.
- SFTP seguir o terminal sem OSC 7 lê a pasta do shell em `/proc` a cada 2 s: exige servidor Linux e `AcceptEnv LC_*` no `sshd` (padrão do Debian e do Ubuntu).
- Arrastar da árvore SFTP para o gerenciador de arquivos não é possível com o `winit`, que não inicia arrasto para fora da janela; soltar arquivos vindos do gerenciador funciona no X11, não no Wayland.
- O terminal não repassa cliques do mouse a programas remotos; a roda vira setas na tela alternativa.
- Instalador Windows sem certificado de assinatura de código gera alerta do SmartScreen.
