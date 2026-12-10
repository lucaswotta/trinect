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
settings-theme-no-home = Sem pasta pessoal para salvar o tema.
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
team-file-missing = arquivo não encontrado
team-file-busy = o arquivo da equipe mudou durante a sincronização várias vezes seguidas; sincronize de novo
team-local-unreadable = equipe { $team }: { $error }. As conexões dela não são gravadas nem sincronizadas até o arquivo carregar.
team-local-not-synced = { $team } não foi sincronizada: { $path } não carregou, e sincronizar uma cópia vazia apagaria as conexões da equipe. Corrija o arquivo, ou remova-o para recriá-lo a partir da última sincronização, e abra o Trinect de novo.
team-git-missing = O git não está instalado: o catálogo da equipe vindo de repositório usa o git do sistema.
team-drop-group = Grupos do seu catálogo não entram no catálogo da equipe { $team }. Mova as conexões, uma a uma ou selecionadas.
team-drop-group-ro = Grupos do seu catálogo não entram no catálogo da equipe { $team }. Mova as conexões, uma a uma ou selecionadas, para um grupo seu.
team-drop-ro = { $group } é somente leitura: vem do catálogo da equipe { $team }. Solte num grupo seu, ou peça a quem cuida desse catálogo para incluir a conexão.
settings-team-note = Um arquivo TOML numa pasta compartilhada ou num repositório git. Aparece na lateral em seção própria. Senhas nunca vão nem vêm: cada pessoa guarda a sua no cofre do sistema. Só sincroniza quando você pede.
team-none = Nenhum catálogo da equipe.
team-kind-git = Repositório git
team-kind-folder = Pasta compartilhada
team-kind-git-long = Repositório git
team-kind-folder-long = Arquivo TOML numa pasta compartilhada
team-kind-csv = Planilha CSV
team-kind-csv-long = Planilha CSV de inventário (somente leitura)
team-kind-url = Endereço web
team-kind-url-long = Lista CSV ou JSON num endereço HTTPS (somente leitura)
team-kind-command = Comando
team-kind-command-long = Lista CSV ou JSON impressa por um comando ou script (somente leitura)
team-json-no-list = o JSON não traz uma lista de máquinas (uma lista, ou "connections", "hosts" ou "machines")
team-command-timeout = o comando passou de { $seconds } s e foi interrompido
team-command-failed = o comando terminou com o código { $code }: { $error }
team-command-not-utf8 = a saída do comando não é texto UTF-8
team-preview-title = Atualizar { $team }?
team-preview-added = { $count ->
    [one] 1 conexão nova
   *[other] { $count } conexões novas
}
team-preview-changed = { $count ->
    [one] 1 conexão alterada
   *[other] { $count } conexões alteradas
}
team-preview-removed = { $count ->
    [one] 1 conexão sai do catálogo
   *[other] { $count } conexões saem do catálogo
}
team-preview-apply = Aplicar
team-preview-skipped = Atualização da equipe não aplicada; o catálogo ficou como estava.
team-csv-no-host = nenhuma coluna da planilha parece ser o endereço (host, IP)
team-mode-ro = Somente leitura
team-mode-rw = Pode editar
team-syncing = Sincronizando…
team-syncing-short = sincronizando…
team-synced-at = Sincronizado às { $at }
team-never-synced = Ainda não sincronizado
team-state = { $state } · { $count ->
    [0] 0 conexões
    [one] 1 conexão
   *[other] { $count } conexões
}
team-sync = Sincronizar
team-sync-now = Sincronizar { $team } agora
team-last-sync = Última sincronização
team-head = Equipe: { $team }
team-remove-hint = Remover { $team } (as conexões dele somem daqui; nada muda na origem)
team-remove-text = { $count ->
    [0] O catálogo sai da lateral.
    [one] O catálogo e a conexão dele saem da lateral.
   *[other] O catálogo e as { $count } conexões dele saem da lateral.
} Nada muda na origem; dá para adicionar de novo.
team-remove = Remover
team-add = Adicionar catálogo da equipe…
team-add-legend = Adicionar catálogo da equipe
team-name = Nome
team-name-hint = Ex.: Suporte N1
team-source = Fonte
team-path = Caminho ou URL
team-permission = Permissão
team-add-sync = Adicionar e sincronizar
team-sync-failed = { $team } não sincronizou: { $error }
team-synced-none = { $team } sincronizado às { $at }: nenhuma mudança.
team-synced = { $team } sincronizado às { $at }: { $received ->
    [0] nada recebido
    [one] 1 conexão recebida
   *[other] { $received } conexões recebidas
}{ $sent ->
    [yes] , suas mudanças enviadas.
   *[no] .
}
team-ro-left-out = { $count ->
    [one] 1 da equipe (somente leitura) ficou de fora.
   *[other] { $count } da equipe (somente leitura) ficaram de fora.
}
team-ro-connection = Somente leitura: copie para o seu catálogo para mudar.
team-ro-group = Somente leitura: renomear, mover e excluir ficam com quem cuida do catálogo.
team-copied-note = Copiada do catálogo da equipe { $team }.
team-conflict-title = Conflito em { $name }
team-conflict-text = Você mudou esta conexão e alguém da equipe { $team } também, desde a última sincronização.
team-conflict-mine = Sua versão
team-conflict-theirs = Da equipe
team-conflict-deleted = excluída
team-copy-to-mine = Copiar para o meu catálogo
team-use-theirs = Usar a da equipe
team-keep-mine = Manter a minha
team-menu-head = { $team }, somente leitura
team-copy-host = Copiar host
team-copied-host = Copiado: { $host }
team-view-data = Ver os dados…
team-ro-menu-hint = Para mudar, copie para o seu catálogo.
team-copied-to-mine = { $name } copiada para o seu catálogo, em Sem grupo.
team-open-all = Abrir todas ({ $count })
team-check-group = Verificar estado do grupo ({ $count })
team-wall-group = Abrir mural do grupo
team-ro-short = Somente leitura.
team-rw-short = Pode editar.
team-ro-group-hint = Renomear, mover e excluir ficam com quem cuida do catálogo
team-rw-group-hint = As mudanças vão para a equipe na próxima sincronização
team-group-ro-hint = Somente leitura: vem do catálogo da equipe
team-group-rw-hint = Catálogo da equipe: mudanças vão para todos ao sincronizar
team-form-title = Conexão da equipe
team-form-ro = Somente leitura: vem do catálogo da equipe { $team }. Para mudar, copie para o seu catálogo.
team-form-rw = Catálogo da equipe { $team }: o que você salvar vai para todos na próxima sincronização. A senha fica só no seu cofre.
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
