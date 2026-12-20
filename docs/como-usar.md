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
- **Arrastar para fora** (Windows): um arquivo da árvore arrastado para fora da janela é baixado e, com o botão ainda pressionado, passa a ser um arraste do Windows: solte no Explorer, na Área de Trabalho ou noutro programa. Enquanto baixa, o rótulo do arraste diz "Baixando…" e a fila mostra o andamento; soltar antes disso cancela o arraste e o download. A cópia fica numa pasta temporária da sessão, apagada quando a aba fecha; o programa onde ela foi solta precisa tê-la copiado ou aberto antes disso. Pastas não saem assim. No Linux a janela não inicia arraste para outros programas (o winit não oferece); use "Baixar".
- **Arrastar para o terminal**: um item da árvore solto na coluna SSH cola o caminho completo.
- A árvore segue o `cd` do terminal. Com o bash do Debian e do Ubuntu, que não avisa a pasta, o Trinect a lê em `/proc` do servidor.

## 4. Várias máquinas

- **Mural**: selecione conexões e "Abrir no mural", ou "Abrir mural do grupo" no menu do grupo. Cada tela é uma conexão VNC ao vivo só para olhar, até 12, na taxa escolhida (0,5 a 5 quadros/s). Com um mural aberto, "Abrir no mural" pergunta o destino: um mural novo ou um aberto que ainda tenha espaço. Cada mural tem aba, taxa e telas próprias, vai para uma janela própria arrastando a sua aba, e fechar um desconecta só as telas dele. Com mais de um mural, o cabeçalho mostra também o consumo somado de todos.
- **Executar em várias**: no menu do grupo ou da seleção. Um comando roda em série ou em paralelo, com revisão antes e a saída de cada máquina depois. `sudo`, `rm` e `reboot` pedem confirmação.
- **Verificar estado**: testa as portas SSH e VNC de um grupo, ou de todo o catálogo com "Verificar tudo" no menu "…". O intervalo e o paralelismo ficam em Configurações > Conexão.

## 5. Importar e catálogo de equipe

- **De outros programas**: menu "…" do catálogo > "Importar de outro programa…" lê Remmina, mRemoteNG, PuTTY, MobaXterm e CSV; "Importar do ~/.ssh/config…" lê o arquivo do OpenSSH. Uma prévia mostra o que entra e o que já existe.
- **De outro Trinect**: "Importar catálogo TOML…" soma ao seu catálogo o arquivo que "Exportar catálogo" ou "Publicar para a equipe" gravou. Conexão com o mesmo id, ou com o mesmo host e as mesmas portas no mesmo grupo, é atualizada em vez de duplicada, e o favorito e o último uso continuam os seus; comando salvo com o mesmo nome também é atualizado. Importar o mesmo arquivo de novo não duplica nada, e "Desfazer" no aviso volta ao catálogo de antes. Se o arquivo trouxer senhas de grupo seladas, o app pede a senha da equipe para guardá-las no cofre.
- **Catálogo de equipe**: Configurações > Catálogo > Catálogos da equipe > "Adicionar catálogo da equipe…", com um nome e o endereço do arquivo da equipe: `http://` ou `https://`, ou um caminho local ou de rede. O arquivo é o TOML do Trinect, o mesmo que "Exportar catálogo" grava. A equipe aparece na lateral, numa seção própria com cadeado: só quem publica o arquivo cria, move, renomeia grupos ou exclui conexões. O Trinect atualiza cada equipe ao abrir e quando você clica em "Atualizar agora"; com o servidor fora do ar, a cópia da última atualização continua valendo.
- **Ao entrar na equipe**: na primeira atualização, se alguma conexão sua tem o mesmo host e as mesmas portas de uma da equipe, o app lista os pares e oferece remover as suas. Ao remover, o favorito, as senhas da conexão, a imagem e o layout passam para a conexão da equipe (o que ela já tem fica), e os seus grupos que ficarem vazios saem também (um grupo com credencial, comando salvo ou publicação fica). "Desfazer" no aviso, ou Ctrl+Z, traz tudo de volta.
- **Ajuste local**: no menu de uma conexão da equipe, "Editar neste computador…" abre o editor. O que você mudar (nome, host, portas, usuário, VNC, SSH, notas, herança da credencial) vale só neste computador e fica nas próximas atualizações; os outros campos seguem a equipe. O grupo é o da equipe: para mudar de grupo, use "Copiar para o meu catálogo". Conexão com algum campo diferente do arquivo da equipe mostra "Ajustada localmente" no editor, com "Voltar ao da equipe", que Ctrl+Z desfaz.
- **Publicar para a equipe**: quem cuida do catálogo monta um grupo próprio e usa o menu do grupo > "Publicar para a equipe…". O grupo vira a raiz do arquivo: os subgrupos aparecem direto sob a equipe, e a credencial do grupo vale para todas as máquinas dela. O arquivo vai para um caminho neste computador ou numa pasta de rede, ou, por SFTP, para uma máquina do catálogo (por exemplo o servidor web que serve o endereço). Comandos salvos do grupo vão junto quando marcados. Publique de novo a cada mudança; os colegas recebem ao abrir o app ou em "Atualizar agora".
- **Senha da equipe**: as senhas da credencial do grupo nunca vão abertas no arquivo. Ao publicar, digite uma senha da equipe de 8 caracteres ou mais, duas vezes (fica no seu cofre), e passe-a aos colegas por fora. Ela sela as senhas e assina o arquivo inteiro: um arquivo alterado depois de publicado, à mão ou no caminho (por exemplo servido por `http://`), não entra, e o colega vê o aviso. Sem senhas no grupo, a senha da equipe é opcional; com ela, o arquivo vai assinado do mesmo jeito. Cada colega a digita uma vez, quando o app pede, e as conexões da equipe entram depois dela; ela fica no cofre dele e só é pedida de novo se mudar. Remover a equipe apaga do cofre a senha da equipe e as senhas de grupo dela.
- No grupo de equipe e no cabeçalho da equipe, "Credenciais padrão do grupo…" deixa usar uma credencial sua no lugar da publicada; ao remover a sua, volta a da equipe.
- Equipes de `git`, planilha CSV, comando ou lista CSV/JSON por endereço, das versões anteriores, saem da lateral ao abrir a 1.1.0. Peça a quem cuida do catálogo o endereço do arquivo da equipe. CSV continua em Importar, como cópia avulsa.

## 6. Atalhos, temas, atualizações e arquivos

- `F1` mostra todos os atalhos; Configurações > Teclado muda qualquer um, avisando conflitos.
- Configurações > Aparência tem os temas Escuro, Claro, Alto contraste e Personalizado (editor de cores com contraste medido ao vivo), e o tema do terminal.
- Configurações > Atualizações procura versões novas no GitHub, uma vez por dia ao abrir (desligável), no canal estável ou de pré-lançamento. A AppImage se troca sozinha e o instalador do Windows roda; o `.deb` é baixado e conferido, com o comando do `apt`. Nenhum pacote é usado sem a assinatura da release conferida.

<p align="center"><img src="media/atualizacoes.png" alt="Configurações, Atualizações" width="600"></p>

Os arquivos ficam em `~/.config/trinect` no Linux e em `%APPDATA%\trinect` no Windows (`catalog.toml`, `preferences.toml`, `known_hosts`, `teams/`). As imagens da grade ficam no cache (`~/.cache/trinect/screens`), e os logs em `~/.cache/trinect/logs`. Quem usava o ShellView, nome anterior do app, tem conexões, senhas e temas copiados na primeira abertura.

## 7. Abrir pelo link trinect://

Um botão ou link em outro sistema (painel, inventário, chamado) abre a máquina numa aba do Trinect. O instalador do Windows e o `.deb` registram o esquema `trinect://`; a AppImage, o `.tar.gz` e o `.zip` não registram.

```text
trinect://open?host=192.0.2.10&user=suporte&name=Caixa%2001&services=ssh,sftp,vnc
trinect://open?id=<id da conexão no catálogo>
```

| Parâmetro | Valor |
|---|---|
| `host` | Endereço da máquina. Obrigatório sem `id`. |
| `id` | Id de uma conexão do catálogo; sem ela no catálogo, vale o `host`. |
| `user` | Usuário SSH. |
| `port` | Porta SSH, ou a porta VNC quando `services` é só `vnc`. |
| `name` | Nome da máquina. |
| `services` | `ssh`, `sftp` e `vnc`, separados por vírgula. |

- Máquina do catálogo (pelo `id`, ou pelo `host`, preferindo a do mesmo `user`): abre com as credenciais dela e do grupo e com os ajustes do catálogo; o link não muda nada nela. Se ela já tem aba aberta, o link leva a essa aba.
- Máquina fora do catálogo: abre a conexão rápida preenchida, sem conectar. Conectar ali é a confirmação, e a senha é digitada ali.
- Com o Trinect aberto, o link vira uma aba da janela aberta.
- O link nunca leva senha, chave ou token: um parâmetro com `pass`, `senha`, `pwd`, `secret`, `token` ou `key` no nome faz o link ser recusado com aviso. As senhas ficam no cofre de cada usuário.

Quem monta o link codifica os valores, como `encodeURIComponent` no JavaScript:

```html
<a href="trinect://open?host=10.29.3.200&name=Loja%20207%20Concentrador&services=ssh,sftp,vnc">Abrir no Trinect</a>
```

```js
const link = `trinect://open?host=${encodeURIComponent(host)}&name=${encodeURIComponent(name)}`;
```

Pela linha de comando, `trinect --open-link "<link>"` faz o mesmo.

## 8. Captura de teclado no GNOME Wayland

No GNOME Wayland, o app pede ao compositor para inibir os atalhos do sistema enquanto a tela remota tem o teclado. Na primeira captura o GNOME pergunta se permite; aceite para que Alt+Tab e Super cheguem à máquina remota. Sem a permissão, as outras teclas continuam indo para a tela remota.

## 9. IA pelo MCP

Um cliente de IA com MCP (Claude Code, Claude Desktop ou outro) abre e opera as máquinas do catálogo pela janela do Trinect, que mostra tudo o que ele faz. Senhas, chaves e o cofre ficam no Trinect: a IA recebe só o resultado.

1. Em Configurações > IA (MCP), marque "Deixar um cliente de IA usar o Trinect por MCP". Desligado, a janela não abre o canal local e `trinect mcp` sai explicando como ligar.
2. Configure o cliente uma vez. A tela de Configurações mostra o comando com o caminho do app instalado.

Claude Code:

```bash
claude mcp add trinect -- trinect mcp
```

No Windows, com o caminho do instalador:

```powershell
claude mcp add trinect -- "C:\Program Files\Trinect\trinect.exe" mcp
```

Claude Desktop, em `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "trinect": { "command": "C:\\Program Files\\Trinect\\trinect.exe", "args": ["mcp"] }
  }
}
```

`trinect mcp` repassa cada chamada à janela aberta por um canal local que só aceita o usuário dono da janela: pipe nomeado `trinect-mcp-<usuário>` no Windows, `trinect-mcp.sock` na pasta de runtime do usuário no Linux. Com o Trinect fechado, só `listar_conexoes` responde, lendo o catálogo do disco; as outras ferramentas pedem para abrir o Trinect.

Enquanto um cliente está conectado, o topo da janela mostra "Claude está usando o Trinect" (ou o nome que o cliente informa). As conexões de um catálogo de equipe ficam fora do alcance da IA até a equipe ser liberada em Configurações > IA (MCP).

| Ferramenta | O que faz |
|---|---|
| `listar_conexoes` | Conexões do catálogo: id, nome, grupo, endereço, serviços, tags, observações e o estado da aba aberta. Sem senha nem chave. |
| `abrir_conexao` | Abre numa aba, só com SSH e SFTP, uma conexão do catálogo (id ou nome) ou um endereço avulso (`usuário@host:porta`). Sem senha guardada, quem digita é o usuário, na janela. Conexão já aberta vem para a frente. |
| `sessao_atual` | A aba em foco: conexão, serviços, estado, observações, tags e grupo. Para "olha esta máquina" sem dizer IP nem nome. |
| `listar_sessoes` / `fechar_sessao` | Abas abertas com o estado de SSH, SFTP e VNC; fecha uma aba pelo número. |
| `resumo_maquina` | Host, tempo ligada e disco da máquina da sessão. |
| `executar_comando` | Roda um comando num canal SSH próprio, fora do terminal do usuário, e devolve saída, erro e código de saída (até 64 KB, o fim; prazo padrão de 60 s, até 600 s). Comandos de leitura da lista em Configurações > IA (MCP) (`df`, `uptime`, `ls`, `cat`, `head`, `tail`, `grep`, `ps`, `free`, `journalctl`, `systemctl status`), sem `;`, `\|`, `&`, `>`, `<`, crase, `$(` nem quebra de linha, rodam direto. Os demais pedem Permitir, com a máquina, o comando exato e as palavras perigosas; "Permitir nesta sessão" libera os seguintes sem palavra perigosa nem `sudo`. |
| `executar_comando_salvo` | Roda um Comando salvo da conexão, com as variáveis preenchidas, pela mesma regra de `executar_comando`; os marcados para confirmar pedem Permitir sempre. |
| `terminal_ler` / `terminal_digitar` | Lê o texto do terminal da aba; digita nele (pede Permitir). |
| `aguardar` | Espera um texto aparecer no terminal, até um prazo. |
| `listar_arquivos` / `ler_arquivo` | Lista uma pasta por SFTP; lê o fim de um arquivo de texto (`.gz` descompactado no servidor). |
| `baixar_arquivo` | Copia um arquivo para este computador, por padrão para Downloads, sem gravar por cima de outro. |
| `enviar_arquivo` / `renomear_arquivo` / `apagar_arquivo` | Envia, renomeia ou move e apaga na máquina (pedem Permitir; apagar pede sempre). |
| `liberar_tela` | Pede acesso à tela (VNC) da sessão: "Deseja liberar o acesso à tela de <máquina> para <cliente>?". Sem a tela aberta na aba, ela abre numa aba nova, só com VNC. A liberação vale até a aba fechar. |
| `tela_capturar` | Imagem da tela liberada, reduzida a 1280 pixels de largura por padrão, no máximo uma por segundo por aba. |
| `tela_clicar` / `tela_arrastar` / `tela_rolar` | Mouse, nas coordenadas da última imagem. |
| `tela_digitar` / `tela_tecla` | Texto e combinações (Enter, F1 a F24, Ctrl+Alt+Del, Alt+Tab). |
| `iniciar_tarefa` / `concluir_tarefa` | Pede a liberação de uma tarefa com descrição e o que ela usa (tela, comandos, arquivos); encerra com um resumo. |

Ver e controlar telas é uma opção à parte em Configurações > IA (MCP), desligada por padrão: a tela pode mostrar dados pessoais de clientes, e a imagem vai ao provedor da IA. Ligada, cada tela ainda pede liberação, e cada clique ou tecla da IA pede Permitir. Tela em "Só ver" recusa o mouse e o teclado da IA.

Uma tarefa liberada deixa a IA usar o que ela pediu (tela, comandos, arquivos) sem novas perguntas naquela aba, até `concluir_tarefa`, até o prazo de Configurações > IA (MCP) (15 minutos por padrão) ou até Interromper, na faixa do topo. Comando com palavra perigosa ou `sudo` continua pedindo Permitir. Com a IA no controle, a tela ganha uma borda; um clique ou tecla do usuário na tela pausa a tarefa até Continuar.
