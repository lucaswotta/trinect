# Tela de configurações, opções das preferências e nomes dos temas.

settings-title = Configurações
settings-language = Idioma
language-system = Do sistema
language-pt-br = Português (Brasil)
language-en = English
settings-release-key = Liberar o teclado capturado

settings-appearance = Aparência
settings-app-theme = Tema do app
settings-terminal-theme = Tema do terminal
settings-terminal-follow = Acompanhar o tema do app
settings-theme-copy = Copiar
settings-theme-delete = Excluir
settings-theme-name = Nome
settings-theme-name-taken = nome vazio ou já usado
settings-theme-dark-base = Base escura
settings-theme-background = Fundo
settings-theme-surface = Janelas e menus
settings-theme-text = Texto
settings-theme-accent = Destaque
settings-theme-normal-colors = Cores normais
settings-theme-bright-colors = Cores brilhantes
settings-theme-cursor = Cursor
settings-theme-selection = Seleção
settings-theme-hint = Os temas prontos não mudam: copie um para editar. As mudanças valem na hora, inclusive na sessão aberta.
theme-light = Claro
theme-custom = Personalizado
theme-dark = Escuro
theme-high-contrast = Alto contraste
theme-trinect-dark = { -app-name } escuro
theme-trinect-light = { -app-name } claro

settings-jpeg-quality = Qualidade JPEG
settings-lossless = sem perdas
settings-jpeg-hint = 0 menor, 9 melhor
settings-compression = Compressão
settings-server-default = a do servidor
settings-compression-hint = 0 rápida, 9 menor
settings-auto-reconnect = Reconexão automática
settings-auto-reconnect-hint = tentar de novo a tela VNC quando a rede cair
settings-machine-summary = Resumo da máquina
settings-machine-summary-hint = mostrar nome, tempo ligado e disco no cabeçalho ao entrar por SSH
settings-open-many = Abrir todas
settings-open-many-unit = conexões sem perguntar
settings-open-many-hint = Acima disso, "Abrir todas" pede confirmação com a contagem. 0 nunca pergunta. As sessões abrem em lotes de { $batch }.

settings-thumbnail-quality = Telas do mural
settings-thumbnail-params = JPEG { $jpeg }, compressão { $compression }, até { $width } px de largura
quality-minimal = Mínima
quality-low = Baixa
quality-medium = Média
quality-high = Alta

settings-known-hosts = Arquivo known_hosts
settings-new-host-key = Chave de host nova
settings-new-host-key-hint = Com "Aceitar e gravar", a chave de uma máquina nunca acessada vai para o known_hosts sem perguntar, e a impressão digital fica no log. Uma chave diferente da gravada sempre bloqueia a conexão. Um grupo do catálogo pode definir o próprio valor.
host-keys-ask = Perguntar
host-keys-accept-new = Aceitar e gravar
settings-keys-dir = Pasta das chaves
settings-keys-dir-hint = Chaves com caminho relativo nas conexões são procuradas na pasta das chaves.

settings-terminal = Terminal
settings-font = Fonte
settings-default-font = Padrão (Hack)
settings-reading-fonts = lendo as fontes instaladas
settings-font-count = { $count ->
    [1] 1 fonte monoespaçada
   *[other] { $count } fontes monoespaçadas
}
settings-font-size = Tamanho
settings-scrollback = Histórico
settings-lines = linhas
settings-terminal-hint = Fonte e histórico valem também para os terminais abertos.

settings-host-keys = Chaves de host salvas
settings-host-keys-count = Chaves de host salvas ({ $count })
settings-host-keys-filter = Filtrar por host
settings-host-keys-none = Nenhuma chave para esse host.
settings-no-config-dir = Sem pasta de configuração: defina HOME ou APPDATA.
settings-no-host-keys = Nenhuma chave salva ainda. A primeira conexão SSH, ou VNC com RSA-AES, a cada host pergunta e grava aqui.
settings-host = Host
settings-algorithm = Algoritmo
settings-fingerprint = Impressão digital
settings-remove = Remover
settings-remove-hint = A próxima conexão volta a perguntar
key-control-right = Ctrl direito

shortcut-search = Buscar no catálogo ou conectar a um host
shortcut-new = Nova conexão
shortcut-open = Abrir conexão de qualquer aba
shortcut-sidebar = Lateral: recolher no catálogo, mostrar ou esconder na sessão
shortcut-undo = Desfazer o último mover, excluir ou importar
shortcut-select-all = Selecionar todas as visíveis
shortcut-edit = Editar a conexão ou renomear o grupo
shortcut-cycle = Passar o foco para a próxima coluna (com Shift, a anterior)
shortcut-group-general = Geral
shortcut-group-catalog = Catálogo
shortcut-group-sessions = Sessões
settings-shortcuts = Atalhos
settings-shortcut-record = Aperte as teclas… Esc cancela
settings-shortcut-default = Padrão
settings-shortcut-reset-all = Restaurar todos
settings-shortcut-swap = Trocar
settings-shortcut-conflict = { $combo } já é de “{ $action }”.
settings-shortcut-release = { $combo } libera o teclado capturado; escolha outra.
settings-shortcut-fixed = { $combo } é fixa: serve para digitar, andar nas listas ou trocar de sessão.
settings-shortcut-system = { $combo } é reservada pelo sistema: pode nunca chegar ao { -app-name }.
settings-shortcut-ctrl-alt = Com a tela VNC capturada, { $combo } vai para a máquina remota, não para o { -app-name }.
settings-shortcut-fixed-note = Setas, Enter, Esc, Delete e Ctrl+1 a 9 são fixos.
settings-theme-text-weak = Texto fraco
settings-theme-panel = Painel
settings-theme-contrast = Contraste
settings-theme-contrast-ok = Todos os pares passam do mínimo.
settings-theme-contrast-fail = { $pair }: { $ratio } (mínimo { $minimum })
settings-theme-export = Exportar TOML
settings-theme-exported = Tema salvo em { $path }.
settings-theme-import = Importar tema
settings-theme-import-hint = ~/tema.{ -app-name }-theme.toml
settings-theme-import-button = Importar
settings-theme-imported = Cores de { $name } carregadas. Salve para aplicar.
settings-theme-import-contrast = Tema recusado: { $count ->
    [one] um par fica
   *[other] { $count } pares ficam
} abaixo do mínimo de contraste ({ $pairs }).
settings-pane-catalog = Catálogo
settings-pane-session = Sessão
settings-pane-keyboard = Teclado
settings-pane-about = Sobre
settings-pane-updates = Atualizações
update-note = Versão { $version }, { $format }. As versões vêm das releases do GitHub, e um pacote só é usado com a assinatura da release conferida.
update-format-appimage = AppImage: a versão nova substitui o arquivo
update-format-deb = pacote .deb: o gerenciador de pacotes instala a versão nova
update-format-installer = instalador do Windows: o instalador novo roda por cima
update-format-manual = .tar.gz, .zip ou compilado: a versão nova se baixa pela página da release
update-check-at-start = Procurar versões novas ao abrir (uma vez por dia)
update-channel = Canal
update-channel-stable = Estável
update-channel-pre = Pré-lançamento (inclui as estáveis)
update-check-now = Procurar agora
update-checking = Procurando versões novas…
update-up-to-date = A versão { $version } é a mais nova do canal.
update-failed = Não deu para procurar ou baixar: { $error }
update-available = Versão { $version } disponível.
update-see = Ver
update-download-install = Baixar e instalar
update-download-deb = Baixar e conferir o .deb
update-open-page = Página da versão
update-manual = Este formato não se atualiza sozinho: baixe o pacote novo na página da versão.
update-downloading = Baixando e conferindo a versão { $version }…
update-verified = Versão { $version } baixada; assinatura e SHA-256 conferidos.
update-deb-command = O .deb foi salvo na pasta de downloads. Instale com:
update-copy-command = Copiar o comando
update-restart = Reiniciar na versão nova
update-run-installer = Abrir o instalador e fechar o trinect
update-bad-signature = a assinatura de SHA256SUMS.txt não confere com a chave do trinect
update-not-listed = { $name } não está na release
update-bad-hash = o SHA-256 de { $name } não é o da release
settings-privacy-note = Sozinho, o app só acessa a rede para procurar versões novas no GitHub, uma vez por dia ao abrir (desligável em Atualizações); não testa as máquinas do catálogo sem você pedir. Ele abre as conexões que você pede, testa as portas quando você manda verificar e sincroniza o catálogo da equipe quando você manda. Senhas ficam no cofre do sistema, nunca no catálogo nem nas preferências.
settings-diagnostics-note = Cada execução grava o log em trinect.log, nesta pasta; as cinco anteriores ficam em trinect.1.log a trinect.5.log, e um travamento deixa ali a mensagem e o backtrace. O log detalhado, ou RUST_LOG=debug, mostra cada passo das conexões; RUST_LOG prevalece sobre a opção.
settings-diagnostics-verbose = Log detalhado das conexões (vale a partir da próxima abertura)
settings-diagnostics-open = Abrir pasta de logs
settings-about-description = Seu acesso remoto que junta VNC, SSH e SFTP numa mesma janela.
settings-about-version = Versão
settings-about-license = Licença
settings-about-repository = Repositório
theme-editor-title = Tema personalizado
theme-editor-base = Base
theme-editor-base-dark = Escura
theme-editor-base-light = Clara
theme-editor-group-surfaces = Fundo e superfícies
theme-editor-group-lines = Contornos
theme-editor-group-text = Texto
theme-editor-group-accent = Acento
theme-editor-group-states = Estados
theme-editor-editing = Editando
theme-editor-save = Salvar
theme-editor-saved = Tema { $name } salvo e aplicado.
theme-editor-contrast-ok = Todos os { $count } pares passam do mínimo.
theme-editor-contrast-fails = { $count ->
    [one] 1 par abaixo do mínimo
   *[other] { $count } pares abaixo do mínimo
}
theme-editor-confirm = { $count ->
    [one] 1 par fica abaixo do mínimo de contraste. Salvar de novo grava assim mesmo.
   *[other] { $count } pares ficam abaixo do mínimo de contraste. Salvar de novo grava assim mesmo.
}
theme-editor-preview-all = Todas
theme-editor-preview-branches = Filiais
theme-editor-preview-servers = Servidores
theme-editor-preview-new = Nova conexão
theme-editor-preview-search = Buscar
theme-editor-preview-down = Fora do ar
theme-editor-preview-ssh = Só SSH
theme-editor-preview-accent = Acento
settings-layout-title = Layout padrão
settings-layout-sftp-width = Largura do SFTP
settings-layout-ssh-width = Largura do SSH
settings-layout-hint = A tela VNC fica com o resto da largura.
settings-narrow-title = Janela estreita
settings-layout-sftp-height = Altura do SFTP
settings-layout-ssh-height = Altura do SSH
settings-narrow-hint = Sem largura para as colunas lado a lado, elas ficam uma embaixo da outra.
settings-layout-restore = Restaurar o layout padrão…
settings-layout-restore-text = SFTP com { $sftp } px, SSH com { $ssh } px, as três colunas à vista e alturas de fábrica no modo empilhado.
settings-restore-title = Restaurar
settings-restore-button = Restaurar configurações padrão…
settings-restore-reset = Voltam ao padrão: tema, idioma, atalhos, layout, terminal, miniaturas, VNC e SSH.
settings-restore-kept = Ficam como estão: catálogo, senhas no cofre, chaves de host conhecidas, as cores do tema Personalizado e os temas de terminal que você criou.
settings-restore-confirm = Restaurar
settings-pane-commands = Comandos
settings-commands-note = Aparecem no botão Comandos do terminal. Os de um grupo valem para as conexões dele e dos subgrupos.
settings-commands-danger = Ao executar, comandos com sudo, rm, reboot, shutdown, mkfs, dd ou systemctl restart sempre pedem confirmação.
settings-commands-filter = Filtrar por nome ou comando
settings-commands-none = Nenhum comando com esse texto.
settings-command-delete = Excluir o comando { $name }
settings-command-run = Executar
settings-command-paste = Só colar no prompt
settings-command-mode = Ao escolher o comando
settings-command-confirm = Pedir confirmação
settings-command-confirm-hint = Pedir confirmação antes de rodar
settings-command-confirm-paste = Colar não executa: você confere antes do Enter
settings-command-confirm-always = Sempre pede: o comando tem { $words }
settings-command-add = Comando
settings-command-new = Novo comando
settings-command-deleted = Comando { $name } excluído.
settings-command-name-hint = Nome no menu, como Espaço em disco
settings-command-line-hint = Comando a enviar, como df -h
settings-commands-vars = Variáveis preenchidas ao enviar: { "{data}" }, { "{host}" }, { "{nome}" }, { "{grupo}" } e uma por tag chave=valor da conexão, como { "{loja}" } de loja=232.
settings-commands-import = Importar
settings-commands-export = Exportar
settings-commands-file = Arquivo TOML da biblioteca de comandos
settings-commands-exported = { $count ->
    [1] 1 comando exportado para { $path }
   *[other] { $count } comandos exportados para { $path }
}
settings-commands-export-failed = exportação falhou: { $error }
settings-commands-imported = { $count ->
    [0] Nenhum comando novo em { $path }
    [1] 1 comando importado de { $path }
   *[other] { $count } comandos importados de { $path }
}
settings-commands-import-failed = importação falhou: { $error }
settings-vault-title = Cofre local de senhas
settings-vault-state = Situação
settings-vault-absent = As senhas ficam no cofre do sistema. Sem Secret Service (sessões mínimas, X remoto), crie aqui um cofre local: um arquivo cifrado com uma senha mestra, pedida de novo a cada abertura do app. Depois de criado, o cofre do sistema deixa de ser usado e as senhas dele não são copiadas.
settings-vault-locked = O cofre local está bloqueado: as conexões abrem sem as senhas guardadas até você digitar a senha mestra.
settings-vault-unlocked = Senhas guardadas em { $path }, cifradas com a senha mestra. Bloquear tira a chave da memória até a próxima senha.
settings-vault-password = Senha mestra
settings-vault-confirm = Repita a senha
settings-vault-create = Criar cofre local
settings-vault-unlock = Desbloquear
settings-vault-lock = Bloquear
settings-vault-short = A senha mestra precisa de { $min } caracteres ou mais.
settings-vault-mismatch = As duas senhas não são iguais.
settings-vault-created = Cofre local criado e desbloqueado.
settings-vault-opened = Cofre local desbloqueado.
settings-vault-closed = Cofre local bloqueado.
team-file-missing = arquivo não encontrado (a pasta de rede está montada?)
team-file-empty = o arquivo está vazio (quem publica pode estar gravando; tente de novo)
team-local-unreadable = equipe { $team }: { $error }. As conexões dela não são gravadas nem atualizadas até o arquivo carregar.
team-local-not-synced = { $team } não foi atualizado: { $path } não carregou, e atualizar uma cópia vazia perderia o que você mudou nela. Corrija o arquivo, ou remova-o para recriá-lo a partir da última atualização, e abra o Trinect de novo.
team-drop-group-ro = Grupos do seu catálogo não entram no catálogo da equipe { $team }. Mova as conexões, uma a uma ou selecionadas, para um grupo seu.
team-drop-ro = { $group } é somente leitura: vem do catálogo da equipe { $team }. Solte num grupo seu, ou peça a quem cuida desse catálogo para incluir a conexão.
settings-team-note = O catálogo que alguém da equipe publica pelo Trinect, lido de um endereço http(s) ou de um caminho (local ou de rede). Aparece na lateral em seção própria, somente leitura, e sincroniza ao abrir o app ou quando você pede.
team-none = Nenhum catálogo da equipe.
team-syncing = Atualizando…
team-syncing-short = atualizando…
team-synced-at = Atualizado às { $at }
team-never-synced = Ainda não atualizado
team-state = { $state } · { $count ->
    [0] 0 conexões
    [one] 1 conexão
   *[other] { $count } conexões
}
team-sync = Atualizar agora
team-sync-now = Atualizar { $team } agora
team-last-sync = Última atualização
team-head = Equipe: { $team }
team-remove-hint = Remover { $team } (as conexões dele somem daqui; nada muda na origem)
team-remove-text = { $count ->
    [0] O catálogo sai da lateral.
    [one] O catálogo e a conexão dele saem da lateral.
   *[other] O catálogo e as { $count } conexões dele saem da lateral.
} Nada muda na origem; dá para adicionar de novo.
team-legacy-removed = A equipe { $team } usava uma fonte que o Trinect não lê mais (git, planilha, comando ou lista CSV/JSON) e saiu da lateral. Peça a quem cuida do catálogo o endereço do arquivo da equipe e adicione de novo.
team-password-title = Senha da equipe { $team }
team-password-text = O arquivo da equipe traz a senha do grupo selada e vem assinado. Digite a senha da equipe, que quem cuida do catálogo passa por fora: ela abre as senhas e confere que ninguém trocou o arquivo no caminho, e as conexões da equipe entram depois dela. Ela fica no cofre e só é pedida de novo se mudar.
team-password-changed = A senha da equipe guardada no cofre não abre mais o arquivo: quem cuida do catálogo trocou a senha. Digite a nova.
team-password-hint = Senha da equipe
team-password-later = Agora não
team-password-open = Abrir
team-password-opening = Abrindo…
team-password-wrong = Senha da equipe errada. Nada foi gravado.
team-password-stored = Senha da equipe guardada no cofre: as máquinas de { $team } usam a credencial do grupo.
import-password-title = Senha da equipe de { $path }
import-password-text = O arquivo importado traz senhas de grupo seladas. Digite a senha da equipe para guardá-las no cofre; ela não fica guardada. Sem ela, as conexões entram e a senha é pedida ao conectar.
import-password-stored = Senhas do grupo guardadas no cofre.
team-seal-damaged = a senha selada no arquivo da equipe está danificada ou foi alterada
team-seal-tampered = o arquivo da equipe foi alterado depois de publicado, à mão ou no caminho; nada dele entrou. Quem cuida do catálogo publica de novo pelo Trinect.
team-seal-missing = o arquivo da equipe veio sem assinatura, mas esta equipe tem senha da equipe; nada dele entrou. Quem cuida do catálogo publica de novo com a senha da equipe.
team-seal-short = A senha da equipe precisa de { $min } caracteres ou mais.
team-seal-failed = não foi possível selar a senha do grupo
publish-menu = Publicar para a equipe…
publish-title = Publicar { $group } para a equipe
publish-note = O grupo vira o catálogo da equipe: os subgrupos dele aparecem direto sob a equipe, e a credencial dele vale para todas as máquinas. Quem adiciona o endereço do arquivo em Configurações > Catálogo > Catálogos da equipe só lê; o app dos colegas nunca escreve nele.
publish-where = Onde gravar
publish-to-path = Arquivo neste computador ou numa pasta de rede
publish-to-machine = Arquivo numa máquina do catálogo, por SFTP (ex.: o servidor web que serve o arquivo)
publish-pick-machine = Escolha a máquina
publish-remote-hint = /var/www/html/trinect/equipe.toml
publish-commands = Comandos salvos que vão junto
publish-password = Senha da equipe
publish-password-hint = Passe aos colegas por fora (pessoalmente ou por mensagem)
publish-password-kept = Guardada no cofre; digite para trocar
publish-password-note = Sela no arquivo as senhas das credenciais do grupo e assina o arquivo: o app dos colegas recusa um arquivo trocado no caminho. Sem senhas no grupo, ela é opcional.
publish-password-confirm = Repita a senha da equipe
publish-password-mismatch = As duas senhas da equipe não são iguais.
publish-path-hint = \\servidor\equipe\equipe.toml
publish-go = Publicar
publish-running = Publicando…
publish-needs-target = Escolha onde gravar o arquivo.
publish-needs-password = Digite a senha da equipe: as senhas do grupo só vão seladas.
publish-done = { $count ->
    [one] 1 conexão
   *[other] { $count } conexões
} de { $group } publicadas em { $path }.
team-remove = Remover
team-add = Adicionar catálogo da equipe…
team-add-legend = Adicionar catálogo da equipe
team-name = Nome
team-name-hint = Ex.: Suporte N1
team-path = Endereço ou caminho
team-add-sync = Adicionar e atualizar
team-sync-failed = { $team } não atualizou: { $error }. A cópia da última atualização continua valendo.
team-synced-none = { $team } atualizado às { $at }: nenhuma mudança.
team-synced = { $team } atualizado às { $at }: { $added ->
    [one] 1 conexão nova
   *[other] { $added } conexões novas
}, { $changed ->
    [one] 1 alterada
   *[other] { $changed } alteradas
}, { $removed ->
    [one] 1 removida
   *[other] { $removed } removidas
}.
team-ro-left-out = { $count ->
    [one] 1 da equipe (somente leitura) ficou de fora.
   *[other] { $count } da equipe (somente leitura) ficaram de fora.
}
team-ro-connection = O grupo de uma conexão da equipe é o da equipe: para mudar de grupo, copie para o seu catálogo.
team-ro-group = Somente leitura: renomear, mover e excluir ficam com quem cuida do catálogo.
team-copied-note = Copiada do catálogo da equipe { $team }.
team-copy-to-mine = Copiar para o meu catálogo
team-menu-head = { $team }, da equipe
team-copy-host = Copiar host
team-copied-host = Copiado: { $host }
team-view-data = Editar neste computador…
team-ro-menu-hint = Mover e excluir ficam com quem cuida do catálogo; para isso, copie para o seu catálogo.
team-copied-to-mine = { $name } copiada para o seu catálogo, em Sem grupo.
team-open-all = Abrir todas ({ $count })
team-check-group = Verificar estado do grupo ({ $count })
team-wall-group = Abrir mural do grupo
team-ro-short = Somente leitura.
team-ro-group-hint = Renomear, mover e excluir ficam com quem cuida do catálogo
team-group-ro-hint = Somente leitura: vem do catálogo da equipe
team-form-title = Conexão da equipe
team-form-local = Vem do catálogo da equipe { $team }. O que você mudar aqui vale só neste computador e fica nas próximas sincronizações; o resto segue a equipe. O grupo é o da equipe.
team-form-adjusted = Ajustada localmente: algum campo difere do catálogo da equipe { $team } e vale só neste computador. O resto segue a equipe.
team-form-revert = Voltar ao da equipe
team-reverted = { $name } voltou ao catálogo da equipe.
team-revert-syncing = A equipe está atualizando agora. Tente "Voltar ao da equipe" quando terminar.
team-migrate-title = Conexões repetidas em { $team }
team-migrate-text = { $count ->
    [one] 1 conexão sua tem o mesmo host de uma da equipe.
   *[other] { $count } conexões suas têm o mesmo host de uma da equipe.
} Remover as suas? O favorito, as senhas da conexão, a imagem e o layout passam para a da equipe, e grupos seus que ficarem vazios saem também. Ctrl+Z desfaz.
team-migrate-row = { $mine } ({ $group }) → { $theirs }
team-migrate-more = e mais { $count }
team-migrate-keep = Manter as minhas
team-migrate-remove = Remover as minhas
team-migrated = { $count ->
    [one] 1 conexão sua saiu
   *[other] { $count } conexões suas saíram
} em favor das da equipe { $team }.
settings-pane-connection = Conexão
settings-reconnect = Ao perder a conexão
settings-check-title = Estado das máquinas
settings-check-when = Quando
settings-check-manual-hint = Só quando você pede: “Verificar tudo” no menu “…” do catálogo ou “Verificar estado” no menu do grupo.
settings-check-what = O que é testado
settings-check-what-text = Só abre e fecha uma conexão TCP na porta de cada serviço marcado (pelo salto, se houver). Nenhum dado é enviado.
settings-check-cost = Custo
settings-check-cost-text = { $count ->
    [0] Nenhuma conexão no catálogo.
    [one] 1 conexão: cerca de { $ports } testes de porta a cada verificação, até { $parallel } ao mesmo tempo.
   *[other] { $count } conexões: cerca de { $ports } testes de porta a cada verificação, até { $parallel } ao mesmo tempo.
}
settings-data-note = Grupos, conexões, tags, observações e comandos. Senhas ficam no cofre do sistema, nunca neste arquivo.
settings-open-folder = Abrir a pasta
settings-export-toml = Exportar TOML…
settings-import-toml = Importar TOML…
settings-import-other = Importar de outro lugar
settings-import-ssh = Importar do ~/.ssh/config…
settings-import-program = Importar de outro programa…
settings-import-note = Mostra uma prévia antes de importar. Senhas nunca vêm do arquivo.
settings-restore-button-title = Restaurar configurações padrão
settings-layout-restore-title = Restaurar o layout padrão
settings-theme-import-toml = Importar tema TOML…
settings-theme-custom-hint = Seu tema: clique para escolher e editar as cores
theme-copy-name = { $name } (cópia)
theme-copy-name-n = { $name } (cópia { $number })
settings-ui-scale = Tamanho da interface
settings-language-hint = A troca vale na hora.
settings-about-system = Sistema
settings-privacy-title = Sem telemetria. O { -app-name } não envia dados de uso.
settings-shortcut-search = Buscar ação ou tecla
settings-shortcut-none = Nenhuma ação com “{ $query }”.
settings-shortcut-back-to = Voltar a { $key }
settings-release-only = Para liberar o teclado, use uma tecla sozinha entre { $keys }.
settings-required = Preencha este campo.
shortcut-settings = Configurações
shortcut-detach = Mover a aba para uma janela própria
settings-pixels = px
# The terminal preview, cut at | into the parts painted in their colors.
settings-terminal-preview = admin@srv01|:|~|$ tail app.log  |WARN| |ERROR| |192.0.2.10
theme-editor-hex = Hex
theme-editor-preview-on = Ligado
settings-catalog-file = Arquivo do catálogo
settings-team-title = Catálogos da equipe
settings-about-files = Configuração
settings-about-releases = Versões no GitHub
settings-about-third-party = Licenças de terceiros
settings-diagnostics-title = Diagnóstico
