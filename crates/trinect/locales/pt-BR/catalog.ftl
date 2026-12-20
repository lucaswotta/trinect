# catalog

## Tela inicial (catalog_view.rs)
catalog-search-hint = Buscar ou conectar a usuário@host
catalog-search-tooltip = Termos separados por espaço precisam bater todos; #linux olha só as tags. usuário@host, host ou host:porta oferece conectar sem salvar.
catalog-clear-search = Limpar a busca
catalog-settings = Configurações
catalog-more = Importar, exportar, verificar e onde fica o catálogo
catalog-import = Importar catálogo TOML…
catalog-export = Exportar catálogo…
catalog-view = Grade com a última tela de cada conexão, ou lista compacta
catalog-view-grid = Grade
catalog-view-list = Lista
catalog-tile-open = Abrir
catalog-tile-no-snapshot = Sem imagem guardada
catalog-tile-no-snapshot-note = A tela é guardada ao fechar a sessão
catalog-tile-no-snapshot-short = sem imagem guardada
catalog-tile-no-screen = terminal e arquivos, sem tela
catalog-tile-not-now = { $when }, não é a tela de agora
catalog-tile-snapshot-hint = A grade mostra a última imagem guardada, não a tela de agora
catalog-snapshot-today = imagem de hoje { $time }
catalog-snapshot-yesterday = imagem de ontem { $time }
catalog-snapshot-day = imagem de { $day } { $time }
catalog-new-connection = Nova conexão
catalog-new-hint = Nova conexão ({ $key })
catalog-all-connections = Todas as conexões
catalog-favorites = Favoritas
catalog-recent = Recentes
catalog-ungrouped = Sem grupo
catalog-ungrouped-hint = Conexões fora de qualquer grupo
catalog-groups = Grupos
catalog-rail-hint = Recolher a lateral (Ctrl+B)
catalog-rail-open-hint = Abrir a lateral (Ctrl+B)
catalog-count = { $count ->
    [1] 1 conexão
   *[other] { $count } conexões
}
catalog-shown-of-total = { $shown } de { $total }
catalog-connect-to = Conectar a { $address } sem salvar
catalog-connect-to-note = nada daqui é salvo
catalog-quick-no-match = Nenhuma conexão do catálogo bate com “{ $query }”. Para guardar depois de entrar, use “Salvar no catálogo” no cabeçalho da sessão.
catalog-nothing-found = Nenhuma conexão com “{ $query }”
catalog-nothing-found-hint = A busca olha nome, host, grupo e tags. Vários termos precisam bater todos; #tag olha só as tags.
catalog-empty-title = Nenhuma conexão aqui
catalog-empty-first = Cadastre a primeira máquina ou traga as que já estão no seu{" "}
catalog-empty-favorites = Marque a estrela de uma conexão para ela aparecer aqui.
catalog-empty-recent = As conexões abertas aparecem aqui.
catalog-empty-group = Este grupo está vazio. Cadastre uma conexão nele ou arraste uma para cá.
catalog-pick-all = Selecionar todas as visíveis (Ctrl+A)
catalog-sort-by = Ordenar por { $column }
catalog-column-name = Nome
catalog-column-host = Host
catalog-column-group = Grupo
catalog-column-state = Estado
catalog-column-tags = Tags
catalog-column-services = Serviços
catalog-column-last-used = Último acesso
catalog-state-connected = Sessão aberta
catalog-state-connecting = Conectando
catalog-state-failed = Não conectou
catalog-last-now = agora
catalog-last-minutes = há { $count } min
catalog-last-hours = há { $count } h
catalog-last-days = { $count ->
    [one] ontem
   *[other] há { $count } dias
}
catalog-picked = { $count ->
    [one] 1 selecionada
   *[other] { $count } selecionadas
}
catalog-open-many = Abrir { $count }
catalog-clear-picked = Limpar a seleção (Esc)
catalog-favorite = Favoritar
catalog-unfavorite = Tirar das favoritas
catalog-rename = Renomear
catalog-group-color = Cor…
catalog-group-view-only = Abrir em Só ver
catalog-group-view-only-parent = Herdado do grupo acima.
catalog-hint-search = Esc limpa a busca
catalog-status-picked = { $count ->
    [one] 1 selecionada
   *[other] { $count } selecionadas
}
catalog-status-found = { $shown } de { $total } com “{ $query }”
catalog-status-one = { $name } · { $host } · último acesso { $last }
catalog-last-never = nunca
catalog-hint-many = Esc limpa a seleção · Delete exclui
catalog-hint-quick = Enter conecta sem salvar · Esc limpa a busca
catalog-new-folder = Novo grupo
catalog-new-subfolder = Novo subgrupo
catalog-delete-folder = Excluir grupo…
catalog-open = Abrir
catalog-edit = Editar…
catalog-duplicate = Duplicar
catalog-move-to-folder = Mover para grupo
catalog-delete = Excluir…
catalog-root = Sem grupo
catalog-wordmark = { -app-name }

## Validação (catalog.rs)
catalog-missing-host = informe o host
catalog-missing-service = Marque ao menos um serviço.
catalog-missing-ssh-user = informe o usuário SSH
catalog-invalid-port = porta { $service } inválida: { $text }

## Editor de conexão (connection_form.rs)
catalog-form-new = Nova conexão
catalog-form-edit = Editar conexão
catalog-form-save = Salvar
catalog-form-cancel = Cancelar
catalog-form-saved-hint = em branco mantém a do cofre
catalog-form-name = Nome
catalog-form-host = Host
catalog-form-host-hint = 192.0.2.10, srv01.exemplo.lan ou usuário@host:porta
catalog-form-tags = Tags
catalog-form-tags-hint = separadas por vírgula
catalog-form-port = Porta
catalog-form-password = Senha
catalog-form-tunnel-disabled = Indisponível: o túnel usa a conexão SSH; marque SFTP ou SSH em Geral. Sem o túnel, a tela só vai cifrada se o servidor VNC usar VeNCrypt X509 ou RSA-AES.
catalog-form-user = Usuário
catalog-form-key-file = Chave privada
catalog-form-key-file-hint = opcional; o agente SSH é tentado antes
catalog-form-passphrase = Senha da chave

## Conexão rápida e linha de comando (form.rs)
form-usage = uso: { -app-name } [--ssh USUÁRIO] [--ssh-port PORTA] [--ssh-key ARQUIVO] [ENDEREÇO]
form-missing-value = { $option } pede um valor
form-unknown-option = opção desconhecida: { $arg }
form-extra-argument = argumento a mais: { $arg }
form-vnc-password = Senha VNC
form-ssh-port = Porta SSH

## Endereço VNC (address.rs)
address-missing = informe o endereço
address-unclosed-bracket = colchete do IPv6 não fechado
address-empty-host = host vazio
address-invalid-port = porta inválida: { $port }
address-invalid-display = display inválido: { $display }
address-invalid = endereço inválido: { $input }

## Cofre (vault.rs)
vault-error = cofre do sistema: { $error }
vault-error-unavailable = cofre do sistema indisponível ({ $error }); sem Secret Service, crie o cofre local em Configurações › Conexão
local-vault-locked = cofre local bloqueado: digite a senha mestra em Configurações › Conexão
local-vault-wrong-password = senha mestra incorreta, ou o arquivo do cofre local foi alterado
local-vault-damaged = o arquivo do cofre local não pôde ser lido
local-vault-replaced = o cofre local foi recriado em outra janela: bloqueie e desbloqueie com a nova senha mestra
local-vault-exists = já existe um cofre local em { $path }
local-vault-random = o sistema não deu números aleatórios para cifrar o cofre local
local-vault-no-folder = sem pasta de configuração para o cofre local

## Editor de conexão em seções
editor-pane-general = Geral
editor-pane-ssh = SSH e SFTP
editor-name-hint = Se ficar vazio, usa o host
editor-group = Grupo
editor-no-group = (sem grupo)
editor-notes = Observações
editor-notes-hint = Ex.: reiniciar só fora do pico
editor-services = Serviços desta máquina
editor-service-sftp = arquivos
editor-service-vnc = tela
editor-service-ssh = terminal
editor-detect-tunnel = A porta VNC não respondeu direto, mas a tela ainda pode abrir pelo túnel SSH; só dá para saber ao conectar. Se não abrir, a sessão segue com terminal e arquivos.
editor-detect-no-ssh = Sem SSH, esta máquina não tem SFTP nem terminal: marque só VNC.
editor-password-vault = Fica no cofre do sistema. Em branco, a senha é pedida ao conectar, com a opção de guardar ou não.
editor-services-note = Cada serviço marcado vira uma coluna da sessão e uma seção à esquerda. SFTP e terminal usam a mesma conexão SSH. As senhas ficam no cofre do sistema, nunca no catálogo.
editor-ssh-off = Marque SSH ou SFTP em Geral para usar estes campos.
editor-vnc-off = Marque VNC em Geral para usar estes campos.
editor-auth = Autenticação
editor-auth-key = Chave
editor-auth-agent = Agente SSH
editor-key-file = Arquivo da chave
editor-key-passphrase = Senha da chave
editor-passphrase-hint = em branco se a chave não tiver senha
editor-agent-note = Usa as chaves carregadas no agente SSH do sistema (SSH_AUTH_SOCK). Nenhuma senha ou chave fica guardada no { -app-name }.
editor-tunnel = Túnel
editor-view-only = Abrir em
editor-view-only-group = Como o grupo
editor-view-only-control = Controle
editor-view-only-on = Só ver
editor-tunnel-check = Passar a tela pelo SSH (recomendado)
editor-tunnel-hint = A tela passa cifrada dentro da conexão SSH.
editor-missing-host = Informe o IP ou o nome da máquina.
editor-missing-key = Informe o arquivo da chave.
editor-invalid-port = Porta inválida: use de 1 a 65535.
editor-unsaved = Há alterações não salvas.
editor-discard = Descartar
editor-keep-editing = Continuar editando
editor-test = Testar conexão
editor-save-connect = Salvar e conectar
editor-close = Fechar (Esc)
editor-test-missing-host = Informe o IP ou o nome da máquina para testar.
editor-test-testing = testando…
editor-test-answered = respondeu, { $server }
editor-test-tunnel = pelo túnel: testado ao conectar
editor-test-closed = porta fechada
editor-test-timeout = sem resposta em { $seconds } s
editor-test-silent = conectou, mas não respondeu
editor-test-no-host = host não encontrado
editor-test-not-service = respondeu, mas não é { $service }
editor-test-no-security = respondeu, { $server }, mas não oferece autenticação que o { -app-name } use (tipos { $types })
editor-test-refused = respondeu, { $server }, mas recusou: { $reason }
editor-test-cut = respondeu, { $server }, mas fechou a conexão na negociação
editor-key-file-hint = ~/.ssh/id_ed25519
catalog-via-hint = Passa pelo salto { $label } ({ $host }:{ $port })
catalog-via-tile = Passa pelo salto { $label }
editor-pane-ports = Portas
editor-jump = Salto (jump host)
editor-jump-direct = Nenhum: conexão direta
editor-jump-other = Outro: usuário@host:porta
editor-jump-invalid = Use usuário@host:porta.
editor-jump-other-hint = usuário@host:porta
editor-jump-hint-catalog = Credencial do salto: a de { $name }. SSH, SFTP e o túnel do VNC passam por ele; se ele cair, a sessão cai junto.
editor-jump-hint-other = O salto entra pelo agente SSH ou pelas chaves de ~/.ssh.
editor-tunnel-hint-jump = A tela passa cifrada dentro da conexão SSH, pelo salto.
editor-ports-note = Encaminhamentos passam pela conexão SSH e pelo salto, se houver. Os marcados em “Ao conectar” iniciam sozinhos; os outros, pelo botão Portas da sessão.
editor-forwards-empty = Nenhum. Ex.: Local -L 15432 → 127.0.0.1:5432 para abrir daqui o PostgreSQL do servidor.
editor-forwards-legend = Local -L: a porta de escuta fica neste computador e o destino é visto do servidor. Remoto -R: o contrário.
editor-forward-add = Encaminhamento
editor-forward-type = Tipo
editor-forward-listen = Escuta
editor-forward-host = Destino
editor-forward-auto = Ao conectar
editor-forward-start = Iniciar
editor-forward-local = Local -L
editor-forward-remote = Remoto -R
editor-forward-remove = Tirar o encaminhamento { $number }
editor-forward-invalid = Encaminhamento { $number }: informe a escuta, o destino e a porta (1 a 65535).

## Importar de outro programa e Várias conexões
catalog-import-other = Importar de outro programa…
catalog-import-ssh = Importar do ~/.ssh/config…
catalog-bulk = Várias conexões…
import-title = Importar de outro programa
import-step-source = Origem
import-step-columns = Colunas
import-step-preview = Prévia
import-step-summary = Resumo
import-source-ssh-config = ~/.ssh/config
import-source-ssh-config-what = hosts do OpenSSH
import-source-remmina = Remmina
import-source-remmina-what = arquivos .remmina
import-source-mremoteng = mRemoteNG
import-source-mremoteng-what = confCons.xml
import-source-putty = PuTTY
import-source-putty-what = sessões salvas
import-source-mobaxterm = MobaXterm
import-source-mobaxterm-what = MobaXterm.ini ou .mxtsessions
import-source-csv = Planilha CSV
import-source-csv-what = uma linha por máquina
import-from-ssh-config = do ~/.ssh/config
import-from-remmina = do Remmina
import-from-mremoteng = do mRemoteNG
import-from-putty = do PuTTY
import-from-mobaxterm = do MobaXterm
import-from-csv = da planilha CSV
import-path = Arquivo ou pasta
import-path-hint = Caminho padrão { $from }. Nada é gravado antes da prévia.
import-template = Baixar modelo CSV
import-template-saved = Modelo salvo em { $path }.
import-next-columns = Próximo: colunas
import-next-preview = Próximo: prévia
import-back = Voltar
import-columns-note = Diga o que cada coluna da planilha é. Separador detectado: { $separator }; { $count ->
    [1] 1 linha
   *[other] { $count } linhas
} além do cabeçalho.
import-columns-need-host = Escolha qual coluna é o host.
import-field-ignore = (ignorar)
import-field-name = Nome
import-field-host = Host
import-field-port = Porta
import-field-user = Usuário
import-field-group = Grupo
import-field-tags = Tags
import-field-services = Serviços
import-read-note = { $total ->
    [1] 1 entrada lida
   *[other] { $total } entradas lidas
} de { $path }: { $new ->
    [1] 1 nova
   *[other] { $new } novas
}, { $duplicates } já no catálogo, { $ignored ->
    [1] 1 ignorada
   *[other] { $ignored } ignoradas
}.
import-destination = Grupos em
import-top = Topo do catálogo
import-duplicates = Duplicatas
import-dup-skip = Pular
import-dup-update = Atualizar
import-dup-copy = Importar como cópia
import-dup-all-skip = Pular todas
import-dup-all-update = Atualizar todas
import-dup-all-copy = Importar todas como cópia
import-merged = juntou SSH e VNC
import-new = nova
import-row-check = Importar { $name }
import-new-group = (novo)
import-exists = já existe
import-exists-hint = Já existe: { $name } (mesmo host e porta)
import-ignored = Ignoradas ({ $count })
import-why-unsupported = { $protocol } não é suportado: o { -app-name } abre VNC, SSH e SFTP.
import-why-wildcard = Curinga: vale para vários hosts, não é uma máquina.
import-why-defaults = Configuração padrão do PuTTY, não é uma máquina.
import-why-no-host = Sem endereço.
import-passwords = Senhas não são importadas: são pedidas ao conectar e guardadas no cofre.
import-run = Importar { $count }
import-done-added = { $count ->
    [1] 1 conexão importada
   *[other] { $count } conexões importadas
} em { $groups }
import-done-updated = { $count ->
    [1] 1 atualizada
   *[other] { $count } atualizadas
}
import-done-skipped = { $count ->
    [1] 1 pulada
   *[other] { $count } puladas
} (duplicata ou desmarcada)
import-done-ignored = { $count ->
    [1] 1 ignorada
   *[other] { $count } ignoradas
} (RDP, Telnet e outras sem suporte)
import-undo = Desfazer a importação
import-show = Ver as importadas
import-copy-name = { $name } (importada)
import-notes = Importada { $from }.
import-read-failed = Não foi possível ler: { $error }
import-nothing = Nenhuma entrada encontrada em { $path }.
import-mremoteng-encrypted = o arquivo está cifrado por inteiro; no mRemoteNG desligue “Encrypt complete connection file” e salve de novo
import-undone = Importação desfeita.
import-applied = { $added ->
    [1] 1 conexão importada
   *[other] { $added } conexões importadas
}{ $updated ->
    [0] {""}
    [1] {" "}e 1 atualizada
   *[other] {" "}e { $updated } atualizadas
} { $from }.
bulk-title = Várias conexões
bulk-range = Faixa de IPs
bulk-to = até
bulk-name = Nome
bulk-start = {"{n}"} começa em
bulk-group = Grupo
bulk-services = Serviços
bulk-user = Usuário
bulk-user-hint = senha pedida ao conectar
bulk-tags = Tags
bulk-tags-hint = separadas por vírgula
bulk-error-network = Use dois IPs da mesma rede /24, como 192.0.2.201 e 192.0.2.220.
bulk-error-order = O último IP precisa vir depois do primeiro.
bulk-error-too-many = No máximo 254 conexões por vez.
bulk-error-service = Marque ao menos um serviço.
bulk-summary = { $total ->
    [1] 1 endereço
   *[other] { $total } endereços
}: { $new ->
    [1] 1 conexão nova
   *[other] { $new } conexões novas
}{ $duplicates ->
    [0] {""}
    [1] , 1 já no catálogo fica de fora
   *[other] , { $duplicates } já no catálogo ficam de fora
}.
bulk-exists = já existe: { $name }
bulk-create = Criar { $count }
bulk-created = { $count ->
    [1] 1 conexão criada
   *[other] { $count } conexões criadas
} em { $group }.
catalog-state-checking = Verificando
catalog-state-up = No ar
catalog-state-ssh-only = Só SSH responde
catalog-state-down = Fora do ar
catalog-state-unchecked = Não verificado
catalog-state-filter = Estado:
catalog-state-filter-hint = Filtrar por estado: { $state }
catalog-state-show = Mostrar
catalog-state-all = Todos os estados
catalog-state-all-short = todos
catalog-state-up-short = no ar
catalog-state-ssh-short = só SSH
catalog-state-down-short = fora do ar
catalog-state-unchecked-short = não verificado
catalog-check-all = Verificar tudo
catalog-check-all-hint = Testa as portas de todas as conexões, até { $max } por vez
catalog-check-all-title = Verificar { $count } conexões?
catalog-check-all-text = Abre e fecha uma conexão TCP com cada máquina do catálogo, até { $max } por vez. Nenhum dado é enviado.
catalog-check-all-yes = Verificar { $count }
catalog-check-screens = Verificar tudo e atualizar as imagens
catalog-check-screen = Verificar e atualizar a imagem
catalog-check-group-screens = Verificar e atualizar as imagens ({ $count })
catalog-check-screens-text = Cada tela VNC que responder abre uma sessão só de leitura para guardar a imagem do card. Uma tela que falhar mantém a imagem anterior.
catalog-check-group = Verificar estado
catalog-check-group-hint = Testa as portas de cada conexão deste grupo, até { $max } por vez
catalog-check-progress = Verificando { $done } de { $total }, até { $max } por vez
catalog-check-cancel = Cancelar
catalog-checked-at = Verificado às { $time }
catalog-sum-up = { $count } no ar
catalog-sum-ssh = { $count } só com SSH
catalog-sum-down = { $count } fora do ar
## Catálogo como o mockup
catalog-connect-before = Conectar a{" "}
catalog-connect-after = {" "}sem salvar
catalog-connect-key = Enter
catalog-empty-filter = Nenhuma conexão neste estado. Troque o filtro de estado para ver as outras.
catalog-found-elsewhere = { $count ->
    [one] 1 conexão com esse texto está fora deste filtro, em outro grupo ou estado.
   *[other] { $count } conexões com esse texto estão fora deste filtro, em outros grupos ou estados.
}
catalog-see-elsewhere = { $count ->
    [one] Ver 1 no catálogo todo
   *[other] Ver { $count } no catálogo todo
}
catalog-services-hint = O que as três barras querem dizer
catalog-services-legend = Três barras, sempre na ordem SFTP · VNC · SSH. Cheia: a conexão tem o serviço. Vazada: não tem.
catalog-services-all = SFTP, VNC e SSH
catalog-services-no-screen = SFTP e SSH, sem tela
catalog-services-screen = Só VNC (tela)
catalog-services-text = Serviços, na ordem das barras: SFTP { $sftp }, VNC { $vnc }, SSH { $ssh }
catalog-service-yes = sim
catalog-service-no = não
catalog-hint-open = Enter abre
catalog-hint-edit = { $key } edita
catalog-hint-find = { $key } busca ou conecta
catalog-hint-help = { $key } atalhos
catalog-delete-folder-hint = { $count ->
    [one] Tem 1 conexão: ela vai
   *[other] Tem { $count } conexões: elas vão
} para o grupo que você escolher
catalog-move-to-group = Mover para grupo
catalog-move-many = Mover { $count } para
catalog-move-search = Buscar grupo
catalog-move-none = Nenhum grupo encontrado
catalog-key-enter = Enter
catalog-key-delete = Delete
catalog-check-cancel-menu = Cancelar a verificação
catalog-where = Onde fica o catálogo
catalog-where-failed = A pasta do catálogo não abriu ({ $error }). O catálogo fica em { $path }.
catalog-where-nowhere = Sem pasta de configuração: o catálogo não é gravado.
catalog-new-one = Uma conexão
catalog-new-other = Várias conexões ou importar
catalog-term-tag = tag
catalog-term-tag-hint = Só nas tags
catalog-term-hint = Nome, host, grupo ou tag
catalog-term-drop = Tirar este termo
catalog-groups-drop-hint = Solte aqui para tirar do grupo
catalog-group-rename-hint = Duplo clique ou F2 renomeia
catalog-group-name-hint = Nome do grupo
catalog-group-name-slash = O nome do grupo não pode ter /.
catalog-group-exists = Já existe o grupo { $name }.
catalog-settings-hint = Configurações ({ $key })
catalog-has-notes = Tem observações
catalog-tile-last = último acesso { $when }
catalog-batch-more = Tags e favoritas
catalog-check-picked-hint = Verifica o grupo { $group } inteiro
catalog-tags = Tags…
catalog-tags-title = { $count ->
    [one] Tags de 1 conexão
   *[other] Tags de { $count } conexões
}
catalog-tags-add = Acrescentar
catalog-tags-remove = Tirar de todas
catalog-tags-count = { $with } de { $total }
catalog-tags-apply = Aplicar
catalog-tags-changed = { $count ->
    [one] Tags de 1 conexão atualizadas.
   *[other] Tags de { $count } conexões atualizadas.
}
catalog-moved-one = { $name } movida para { $folder }.
catalog-moved-out = { $name } ficou sem grupo.
catalog-color-changed = Cor de { $group } trocada.
catalog-group-deleted-moved = Grupo { $name } excluído; { $count ->
    [one] 1 conexão foi
   *[other] { $count } conexões foram
} para { $folder }.
catalog-delete-group-title = Excluir grupo
catalog-delete-group-title-named = Excluir { $name }
catalog-delete-group-empty = Excluir o grupo “{ $name }”? Ele está vazio.
catalog-delete-group-has = O grupo tem { $count ->
    [1] 1 conexão
   *[other] { $count } conexões
}.
catalog-delete-group-has-subgroups = O grupo tem { $count ->
    [1] 1 conexão
   *[other] { $count } conexões
} e { $subgroups ->
    [1] 1 subgrupo
   *[other] { $subgroups } subgrupos
}, que saem junto.
catalog-delete-group-move-to = Mover para
catalog-delete-group-undo = Dá para desfazer logo depois, pelo aviso ou com Ctrl+Z.
catalog-delete-group-confirm = Excluir
catalog-delete-group-confirm-move = Excluir e mover { $count }
catalog-open-many-title = Abrir { $count } conexões?
catalog-open-many-text = Vão abrir { $count } sessões, { $batch } conectando por vez. O aviso na barra de status mostra o andamento e tem "Parar".
catalog-open-many-yes = Abrir { $count }
catalog-down-title = { $name } estava fora do ar
catalog-down-title-many = { $count } estavam fora do ar
catalog-down-port = a porta { $port }
catalog-down-and = {" "}e{" "}
catalog-down-one-before = Na verificação das { $time }, { $ports } de{" "}
catalog-down-one-after = { $count ->
    [one] {" "}não respondeu.
   *[other] {" "}não responderam.
}
catalog-down-many = Na última verificação não responderam: { $names }.
catalog-down-wait = {" "}Conectar agora deve levar { $seconds } s e falhar.
catalog-down-checking = Verificando { $count ->
    [one] 1 conexão
   *[other] { $count } conexões
}…
catalog-down-still = { $count ->
    [one] Continua
   *[other] Continuam
} fora do ar às { $time }: { $names }.
catalog-down-recheck = Verificar de novo
catalog-down-open-up = { $count ->
    [one] Abrir só a que está no ar
   *[other] Abrir só as { $count } no ar
}
catalog-down-try = Tentar mesmo assim
catalog-form-copy = Editar a cópia
color-title = Cor de { $group }
color-area = Saturação e brilho
color-area-hint = Setas: esquerda e direita mudam a saturação; cima e baixo, o brilho
color-hue = Matiz
color-hex = Hexadecimal
color-hex-hint = Use 6 dígitos hexadecimais, como #2f6f6b.
color-suggestions = Sugestões
color-suggestion = Sugestão { $color }
color-where = Onde a cor aparece (mínimo 3:1 para marcador)
color-on-side-light = Lateral, tema claro
color-on-side-dark = Lateral, tema escuro
color-on-section-light = Seção do catálogo, claro
color-on-section-dark = Seção do catálogo, escuro
color-ratio = { $whole },{ $tenth }:1
color-below = { $ratio } · abaixo de 3:1; sugestão
color-text-over = Texto sobre a cor
color-text-chosen = { $color }, { $ratio } (escolhido sozinho)
color-black = preto
color-white = branco
color-use = Usar esta cor
sheet-title = Atalhos de teclado
sheet-help = Folha de atalhos
sheet-group-vnc = Tela VNC
sheet-release = Liberar o teclado capturado
sheet-group-fixed = Fixos
sheet-fixed-arrows-key = Setas, Home e End
sheet-fixed-arrows = Andar no catálogo e na árvore de grupos
sheet-fixed-enter = Abrir a selecionada
sheet-fixed-esc = Fechar janela ou menu; limpar seleção e busca
sheet-fixed-delete = Excluir a selecionada
sheet-fixed-numbers-key = Ctrl+1 a Ctrl+9
sheet-fixed-numbers = Ir para a sessão N (segure Ctrl para ver o número)
sheet-fixed-click-key = Ctrl+clique e Shift+clique
sheet-fixed-click = Somar à seleção e selecionar intervalo
sheet-fixed-find = Buscar no histórico do terminal
sheet-fixed-ip-key = Ctrl+clique num IP
sheet-fixed-ip = Conexão rápida àquele host, no terminal
sheet-group-services = Símbolo de serviços
sheet-about = Sobre o { -app-name }
sheet-guide = Guia de uso
sheet-guide-url = https://github.com/lucaswotta/trinect/blob/main/docs/como-usar.md
sheet-change = Mudar os atalhos…
catalog-open-screen = Abrir só a tela
catalog-open-terminal = Abrir só o terminal
catalog-open-files = Abrir só os arquivos
catalog-empty-first-end = .
## Importar do ~/.ssh/config (ssh_import_view.rs)
ssh-import-title = Importar do ~/.ssh/config
ssh-import-note = Lido de ~/.ssh/config. As conexões entram com SSH e SFTP marcados; senha nunca vem do arquivo.
ssh-import-group = Grupo de destino
ssh-import-group-default = Importadas do SSH
ssh-import-run = Importar { $count }
ssh-import-known = Já está no catálogo como { $name }.
ssh-import-source = ~/.ssh/config
ssh-import-done = { $count ->
    [1] 1 conexão importada
   *[other] { $count } conexões importadas
} para { $group }.
catalog-inherit-credentials = Usar credenciais do grupo
catalog-inherit-credentials-hint = O login SSH e as senhas SSH e VNC que faltarem vêm das credenciais padrão dos seus grupos.
catalog-inherit-credentials-done = { $count ->
    [0] As conexões escolhidas já usam as credenciais do grupo.
    [one] 1 conexão passa a usar as credenciais do grupo.
   *[other] { $count } conexões passam a usar as credenciais do grupo.
}
group-credential-menu = Credenciais padrão do grupo…
group-credential-title = Credenciais padrão de { $group }
group-credential-note = Valem para as conexões que herdam, neste grupo e nos subgrupos. Cada conexão pode sobrescrever.
group-credential-count = { $count ->
    [one] 1 conexão herda.
   *[other] { $count } conexões herdam.
}
group-credential-password-hint = fica no cofre do sistema
group-credential-agent = Usa as chaves carregadas no agente SSH do sistema.
group-credential-vnc-password = Senha VNC
group-credential-vnc-note = Vale para as conexões que herdam e não têm senha VNC própria. Em branco mantém a do cofre.
group-credential-forwards = Encaminhamentos
group-credential-forwards-hint = -L 15432 → 127.0.0.1:5432
group-credential-forwards-note = Um por linha. Valem para todas as conexões do grupo e dos subgrupos, além dos encaminhamentos de cada uma, e começam ao conectar.
group-credential-forward-invalid = Linha { $line }: use -L ou -R, a porta de escuta e destino:porta (1 a 65535).
group-credential-no-jump = Nenhum
group-credential-remove = Remover
group-credential-saved = Credenciais padrão salvas. { $count ->
    [0] Nenhuma conexão herda.
    [one] 1 conexão herda.
   *[other] { $count } conexões herdam.
}
group-credential-removed = Credenciais padrão removidas; as conexões passam a usar as próprias.
editor-inherit-from = Herdado de{" "}
editor-inherit-own = Credencial própria; { $group } tem credenciais padrão.
editor-inherit-override = Sobrescrever
editor-inherit-back = Voltar a herdar
editor-inherit-password = senha do cofre
editor-inherit-key = chave { $path }
editor-inherit-agent = agente SSH
editor-inherit-via = via { $name }
editor-vnc-inherit = Herdar as credenciais de { $group }
editor-vnc-user-hint = só se o servidor pedir (RealVNC com login do sistema, conta do macOS no Compartilhamento de Tela, UltraVNC com MS-Logon, este só por túnel SSH)
editor-vnc-ca = Certificado da CA
editor-vnc-ca-hint = arquivo PEM, só para servidor VeNCrypt X509
editor-vnc-inherited = Sem senha própria, usa a senha VNC de { $group }, se houver.
editor-vnc-own = Não herda: { $group } tem credenciais padrão.
editor-key-pick = Escolher…
editor-key-pick-none = Nenhuma chave com .pub em ~/.ssh
import-separator-semicolon = ponto e vírgula
import-separator-comma = vírgula
import-separator-tab = tabulação
import-destination-hint = Cada pasta da origem vira um grupo aqui dentro; grupo seu com o mesmo nome é reaproveitado
import-ignored-show = Ver as entradas
import-passwords-legend = Senhas
import-done-no-passwords = Nenhuma senha importada: pedidas ao conectar
bulk-credential = Credencial
