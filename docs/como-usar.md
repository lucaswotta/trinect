# Como usar o Trinect

Passo a passo para quem abre o app pela primeira vez. As imagens usam máquinas de demonstração nos endereços 192.0.2.x, reservados para documentação. Em inglês: [how-to-use.md](how-to-use.md).

## 1. A primeira conexão e o primeiro grupo

Na primeira abertura o catálogo está vazio. "Nova conexão" (`Ctrl+N`) abre o cadastro:

<p align="center"><img src="media/form-conexao.png" alt="Cadastro de uma conexão" width="600"></p>

- **Nome** e **Host**: o nome aparece no catálogo; em branco, vale o host.
- **Grupo**: escolha um existente ou crie com "Novo grupo" (o `+` da lateral). Grupos aninham ("Produção / Web"), e arrastar uma conexão para um grupo da lateral a move.
- **Serviços desta máquina**: marque só o que a máquina tem. Cada serviço vira uma coluna da sessão. SFTP e terminal usam a mesma conexão SSH.
- **SSH e SFTP**: usuário, porta e autenticação (senha, chave ou agente SSH), host de salto e encaminhamentos de porta.
- **VNC**: porta, senha e "Túnel" (o VNC passa pela conexão SSH), ligado por padrão.
- "Testar conexão" confere as portas antes de salvar.

Senhas ficam no cofre do sistema (Secret Service no Linux, Gerenciador de Credenciais no Windows), nunca no `catalog.toml`.

### Credenciais do grupo

Quando várias máquinas usam o mesmo login, o botão direito no grupo abre "Credenciais padrão do grupo…": usuário, senha ou chave, senha VNC, host de salto e encaminhamentos. As conexões com "Usar credenciais do grupo" herdam esses valores, também nos subgrupos, e cada uma pode sobrescrever o que precisar.

## 2. A sessão

Duplo clique ou `Enter` numa conexão abre a sessão numa aba. As colunas aparecem lado a lado (SFTP, VNC e SSH); quando a janela é estreita, elas empilham.

- Cada coluna minimiza pelo `–` do título, e os divisórios mudam a largura. "Fixar layout desta conexão", no botão de layout da barra da sessão, guarda o arranjo para a próxima vez.
- **Teclado capturado**: um clique na tela remota manda teclado e mouse para ela, com Alt+Tab e Super. O Ctrl direito solta o teclado (configurável em Configurações > Teclado: Ctrl direito, F9 a F12 ou Pause).
- **Só ver**: o ícone de olho na coluna VNC deixa olhar sem mexer. "Abrir em Só ver", no menu do grupo, vale para todas as conexões do grupo.
- `Ctrl+Shift+T` abre outra conexão em nova aba; `Ctrl+1` a `Ctrl+9` trocam de aba; `F6` passa o foco para a próxima coluna.

### Abas em janelas próprias

Para ver duas máquinas lado a lado ou deixar uma tela noutro monitor, segure a aba e arraste para fora da barra: a sessão abre numa janela própria onde foi solta, sem reconectar. Também pelo menu da aba ("Mover para nova janela") ou por `Ctrl+Shift+N`.

<p align="center"><img src="media/janela-separada.png" alt="Sessão numa janela separada ao lado do catálogo" width="900"></p>

- Arrastar uma aba para a barra de outra janela junta as duas; arrastar de volta para a barra principal a devolve na posição solta. `Esc` cancela o arrasto.
- Duplo clique na aba de uma janela separada, ou "Voltar para a janela principal" no menu, também devolve.
- Cada conexão lembra a posição e o tamanho da sua janela; se o monitor não existir mais, a janela abre na tela principal.
- No Wayland quem decide a posição das janelas é o compositor, e uma aba volta de outra janela pelo duplo clique ou pelo menu.

### Arquivos pelo VNC

Com servidores UltraVNC e TightVNC 2, a coluna VNC envia e recebe arquivos sem SSH.

- **Enviar**: arraste arquivos do gerenciador de arquivos para a tela remota, copie-os e cole com `Ctrl+V` com a tela em foco, ou use "Enviar arquivos…" no painel de arquivos. Eles vão para a pasta que o painel mostra: de início a Área de Trabalho do usuário no UltraVNC e a Área de Trabalho pública (`C:\Users\Public\Desktop`) no TightVNC, que roda como serviço. Um arquivo de mesmo nome não é substituído: o novo ganha `(2)`.
- **Baixar**: o ícone de pasta na barra da coluna VNC abre o painel com as pastas do computador remoto; um clique num arquivo o grava na pasta de downloads. O painel mostra o andamento, e "Cancelar" interrompe sem deixar arquivo pela metade.
- Só arquivos: pastas vão pelo SFTP. Uma transferência interrompida pela queda da conexão não continua de onde parou.
- TigerVNC, RealVNC, x11vnc e o VNC do macOS não têm transferência de arquivos num protocolo aberto; soltar um arquivo na tela deles avisa e sugere o SFTP. O UltraVNC recusa quando a transferência está desligada nas opções dele ou quando a sessão entrou com a senha de só ver.
- Com o UltraVNC rodando como serviço, transferir com a estação bloqueada ou sem usuário logado faz o servidor fechar a conexão, e o Trinect reconecta. Por isso a permissão só é pedida na primeira ação de arquivo, e conectar a uma estação bloqueada não é afetado.
- Soltar na tela VNC depende de o Windows dizer onde o arquivo caiu. No Linux, use "Enviar arquivos…" no painel.
- O formato `files` da área de transferência estendida do RFB não é usado: nenhum servidor conhecido o implementa.

## 3. SFTP

- **Enviar**: arraste arquivos do gerenciador de arquivos para a árvore (X11 e Windows), use "Enviar arquivos para esta pasta…" no menu de uma pasta ou "Enviar arquivos…" na fila vazia. A fila mostra o andamento, e uma transferência interrompida continua de onde parou.
- **Wayland**: numa sessão Wayland, arquivos soltos do gerenciador de arquivos não chegam à janela. Use "Enviar arquivos…", ou abra o Trinect com `WAYLAND_DISPLAY=` (vazio) para que ele use o XWayland, onde soltar arquivos funciona: `WAYLAND_DISPLAY= trinect`.
- **Baixar**: "Baixar" grava na pasta de downloads, "Baixar para…" pergunta a pasta, e "Abrir pasta" na fila mostra o arquivo.
- **Abrir no editor**: duplo clique num arquivo o abre no programa do sistema; ao salvar, o Trinect reenvia para o servidor.
- **Arrastar para o terminal**: um item da árvore solto na coluna SSH cola o caminho completo.
- A árvore segue o `cd` do terminal. Com o bash do Debian e do Ubuntu, que não avisa a pasta, o Trinect a lê em `/proc` do servidor.

## 4. Várias máquinas

- **Mural**: selecione conexões e "Abrir no mural", ou "Abrir mural do grupo" no menu do grupo. Cada tela é uma conexão VNC ao vivo só para olhar, até 9, na taxa escolhida (0,5 a 5 quadros/s). O mural também vai para uma janela própria arrastando a sua aba.
- **Executar em várias**: no menu do grupo ou da seleção. Um comando roda em série ou em paralelo, com revisão antes e a saída de cada máquina depois. `sudo`, `rm` e `reboot` pedem confirmação.
- **Verificar estado**: testa as portas SSH e VNC de um grupo, ou de todo o catálogo com "Verificar tudo" no menu "…". O intervalo e o paralelismo ficam em Configurações > Conexão.

## 5. Importar e catálogo de equipe

- **De outros programas**: menu "…" do catálogo > "Importar de outro programa…" lê Remmina, mRemoteNG, PuTTY, MobaXterm e CSV; "Importar do ~/.ssh/config…" lê o arquivo do OpenSSH. Uma prévia mostra o que entra e o que já existe.
- **Catálogo de equipe**: Configurações > Catálogo > Catálogos da equipe. A fonte pode ser um arquivo TOML numa pasta compartilhada, um repositório `git`, uma planilha CSV, uma lista CSV ou JSON num endereço HTTPS, ou a saída de um comando. Pasta e `git` podem ser editados por todos; planilha, endereço e comando são somente leitura, e cada atualização mostra antes o que entra, muda e sai. A equipe aparece na lateral, numa seção própria.

## 6. Atalhos, temas, atualizações e arquivos

- `F1` mostra todos os atalhos; Configurações > Teclado muda qualquer um, avisando conflitos.
- Configurações > Aparência tem os temas Escuro, Claro, Alto contraste e Personalizado (editor de cores com contraste medido ao vivo), e o tema do terminal.
- Configurações > Atualizações procura versões novas no GitHub, uma vez por dia ao abrir (desligável), no canal estável ou de pré-lançamento. A AppImage se troca sozinha e o instalador do Windows roda; o `.deb` é baixado e conferido, com o comando do `apt`. Nenhum pacote é usado sem a assinatura da release conferida.

<p align="center"><img src="media/atualizacoes.png" alt="Configurações, Atualizações" width="600"></p>

Os arquivos ficam em `~/.config/trinect` no Linux e em `%APPDATA%\trinect` no Windows (`catalog.toml`, `preferences.toml`, `known_hosts`, `teams/`). As imagens da grade ficam no cache (`~/.cache/trinect/screens`), e os logs em `~/.cache/trinect/logs`. Quem usava o ShellView, nome anterior do app, tem conexões, senhas e temas copiados na primeira abertura.

## 7. Captura de teclado no GNOME Wayland

No GNOME Wayland, o app pede ao compositor para inibir os atalhos do sistema enquanto a tela remota tem o teclado. Na primeira captura o GNOME pergunta se permite; aceite para que Alt+Tab e Super cheguem à máquina remota. Sem a permissão, as outras teclas continuam indo para a tela remota.
