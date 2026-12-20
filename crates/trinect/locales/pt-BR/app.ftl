# Janela principal: sessão, diálogos e linha de status.

# Nome do app em todo texto; renomear é trocar só este valor.
-app-name = trinect

app-no-config-dir = sem pasta de configuração: o catálogo não será salvo
app-start-failed-title = { -app-name } não abriu
app-start-failed = O { -app-name } não conseguiu abrir a janela neste computador. Último erro: { $error }. O log com os detalhes fica em { $folder }.
app-font-missing = fonte { $font } não encontrada; o terminal usa a padrão
app-catalog-not-saved = catálogo não salvo: { $error }
app-settings-not-saved = configurações não salvas: { $error }
app-file-unreadable = { $error }. Nada é gravado por cima dele: uma cópia fica ao lado antes da primeira gravação.
app-file-kept = O arquivo que não carregou foi copiado para { $path } antes de ser gravado por cima.
catalog-newer-format = gravado por um Trinect mais novo (formato de catálogo { $format }); atualize o Trinect para abri-lo
app-migrated = Dados da versão anterior copiados para { $folders }. As pastas antigas ficaram como estavam.
app-migration-failed = { $from } não foi copiada para { $to }: { $error }. A pasta antiga ficou como estava.
app-disconnected = Conexão encerrada: { $error }
app-disconnected-by-server = Conexão encerrada pelo servidor
app-copy-of = { $name } (cópia)
app-delete-title = { $count ->
    [one] Excluir conexão
   *[other] Excluir { $count } conexões
}
app-delete-question = { $count ->
    [one] Excluir “{ $name }”? Dá para desfazer logo depois, pelo aviso ou com Ctrl+Z.
   *[other] Excluir estas conexões? Dá para desfazer logo depois, pelo aviso ou com Ctrl+Z.
}
app-delete = { $count ->
    [one] Excluir
   *[other] Excluir { $count }
}
app-cancel = Cancelar
app-close = Fechar
app-import-title = Importar catálogo TOML
app-import = Importar
app-export-title = Exportar catálogo
app-export = Exportar
app-export-replace = Substituir
app-export-exists = Já existe um arquivo em { $path }. Clique em Substituir para gravar por cima ou mude o nome.
app-catalog-file-hint = Arquivo TOML; senhas nunca entram nele.
app-exported = { $count ->
    [1] 1 conexão exportada para { $path }
   *[other] { $count } conexões exportadas para { $path }
}
app-export-failed = exportação falhou: { $error }
app-imported = { $count ->
    [1] 1 conexão importada de { $path }; a senha é pedida ao conectar
   *[other] { $count } conexões importadas de { $path }; as senhas são pedidas ao conectar
}
app-imported-replaced = { $count ->
    [1] 1 conexão deste catálogo foi substituída pela versão do arquivo
   *[other] { $count } conexões deste catálogo foram substituídas pela versão do arquivo
}
app-import-failed = importação falhou: { $path }: { $error }
app-quick-connect = Conexão rápida
app-connect = Conectar
app-connecting = Conectando a { $name }…
app-host-key-title = Chave de host desconhecida
app-host-key-first = {"Primeira conexão "}{ $protocol }{" a "}
app-host-key-algorithm = . Chave { $algorithm }:
app-host-key-check = Confira a impressão digital com quem administra o host antes de confiar. Na dúvida, cancele.
app-host-key-trust-all = Confiar nas { $count } da fila
app-host-key-trust = Confiar e conectar
app-key-changed-title = A chave de host de { $name } mudou
app-key-changed-blocked = {"Conexão bloqueada. "}
app-key-changed-why = {" "}apresentou uma chave diferente da gravada. Pode ser o servidor reinstalado ou alguém se passando por ele para ler senhas e comandos.
app-key-changed-recorded = Gravada
app-key-changed-offered = Apresentada agora ({ $algorithm })
app-key-changed-confirm = Confirme a chave nova com quem administra { $name }. Só depois de confirmar, remova a chave antiga; a nova vai aparecer para conferência.
app-key-changed-copy = Copiar detalhes
app-key-changed-copied = Detalhes copiados: host, as impressões digitais e o arquivo known_hosts.
app-key-changed-details =
    { $address }
    Gravada: { $recorded }
    Apresentada agora: { $algorithm } { $offered }
    { $file }
app-key-changed-forget = Remover a chave antiga…
app-forget-key-title = Remover a chave antiga
app-forget-key-only = Remova só se quem administra { $name } confirmou que a chave mudou.
app-forget-key-type = Digite o host
app-forget-key-done = Chave antiga de { $name } removida. Ao conectar, confira a nova.
app-grab-full = captura total
app-grab-none = sem captura de atalhos do sistema
app-grab-release = { $capture }, { $key } libera o teclado
app-settings = Configurações
app-disconnect = Desconectar
app-all-minimized = Todas as colunas estão minimizadas.
app-monitor = Monitor { $number } ({ $width }×{ $height })
app-all-monitors = Todos os { $count } monitores
app-all = Todos
app-minimize-column = Minimizar a coluna { $column }
app-show-column = Mostrar a coluna { $column }
app-no-ssh-login = Sem login SSH nesta conexão.
app-via-tunnel = { $address } pelo túnel SSH de { $host }
app-connect-timeout = tempo esgotado ao conectar em { $address }
tabs-catalog = Catálogo
tabs-open = Abrir conexão ({ $key })
opener-hint = Buscar no catálogo ou digitar usuário@host
opener-clear = Limpar a busca
opener-keys = ↑↓ escolhe, Enter abre, { $new } cria uma conexão, Esc fecha. Um endereço que não está no catálogo abre a conexão rápida.
opener-quick = Conectar a { $address }
opener-quick-detail = conexão rápida
opener-open-tab = { $host } · aba aberta
opener-new = Nova conexão…
tabs-close = Fechar a aba
window-minimize = Minimizar
window-maximize = Maximizar
window-restore = Restaurar
window-close = Fechar a janela
app-session-closed = Sessão com { $name } fechada.
app-snapshot-bad-id = id de conexão inválido
app-snapshot-bad-file = arquivo de imagem inválido
app-snapshot-error = A última tela de { $name } não foi guardada: { $error }
app-session-error = { $name }: { $error }
app-reopen = Reabrir
notice-close = Fechar o aviso
status-catalog = { $connections ->
    [1] 1 conexão
   *[other] { $connections } conexões
} · { $sessions ->
    [0] nenhuma sessão aberta
    [1] 1 sessão aberta
   *[other] { $sessions } sessões abertas
}
status-session-hint = { $sidebar } lateral · { $cycle } troca de coluna · F1 atalhos
status-session-hint-vnc = { $key } libera o teclado · { $sidebar } lateral · { $cycle } troca de coluna · F1 atalhos
status-session = { $name }: { $state ->
    [connecting] conectando
    [reconnecting] reconectando
    [failed] não conectou
    [lost] desconectada
   *[connected] conectada
}

## Catálogo: desfazer (main.rs)
app-moved = { $count ->
    [one] Conexão movida para { $folder }.
   *[other] { $count } conexões movidas para { $folder }.
}
app-group-moved = Grupo movido: { $name }.
app-group-renamed = Grupo renomeado: { $name }.
app-group-deleted = Grupo { $name } excluído.
app-deleted = { $count ->
    [one] { $name } excluída.
   *[other] { $count } conexões excluídas.
}
app-undo = Desfazer
app-undone = Desfeito.
open-many-progress = Abrindo { $started } de { $total } conexões
open-many-stop = Parar
app-nothing-to-undo = Nada para desfazer.

## Falha da sessão (failure.rs, main.rs)
failure-open-title = Não foi possível conectar a { $name }
failure-lost-title = A conexão com { $name } caiu
failure-step = Conexão a { $name }
failure-at = às { $time }
failure-guidance = { $cause ->
    [vendor] O protocolo de autenticação da RealVNC não é público, por isso o { -app-name } não o implementa.
    [timeout] O host não respondeu em { $seconds } s. Confira se a máquina está ligada, o endereço e se a rede deixa passar a porta { $port }.
    [refused] O host recusou a conexão. Confira a porta e se o serviço está no ar.
    [auth] O login foi recusado. Confira usuário, senha e chave no editor da conexão.
    [address] O endereço não foi encontrado. Confira o nome ou o IP no editor da conexão.
   *[other] Confira os dados da conexão e a rede, e tente de novo.
}
session-ssh-failed = { $reason }. A tela de { $name } abriu direto na porta do VNC, sem túnel. Clique em SFTP ou SSH no cabeçalho para ver o motivo.
session-vnc-failed = A tela de { $name } não abriu: { $reason }. Terminal e arquivos seguem disponíveis.
session-vnc-lost = A tela de { $name } caiu: { $reason }. Terminal e arquivos seguem abertos.
failure-retry = Tentar de novo
failure-edit = Editar conexão
failure-copy = Copiar detalhes
failure-copied = Detalhes copiados: o que falhou, a mensagem e o horário.
failure-stopped = tentativas interrompidas
failure-ssh-closed = a conexão SSH foi encerrada
lost-head = Conexão perdida
lost-reconnect = Reconectar agora
lost-stop = Parar
lost-next = Nova tentativa em { $seconds } s, tentativa { $attempt } de { $max }.
lost-trying = Tentando agora, tentativa { $attempt } de { $max }.
lost-gave-up = Sem conexão após { $max } tentativas.
lost-kept = O histórico do terminal e a fila de transferências foram mantidos.
lost-reason = { $cause ->
    [vendor] autenticação própria da RealVNC
    [timeout] tempo esgotado
    [refused] conexão recusada
    [auth] login recusado
    [address] endereço não encontrado
   *[other] { $error }
}

session-state-reconnecting = Reconectando
session-state-failed = Não conectou
session-state-disconnected = Desconectada
session-close-tab = Fechar a aba
session-column-hint = Mostrar ou minimizar a coluna { $column }
session-divider-width = Largura da coluna { $column }
session-divider-height = Altura da coluna { $column }
session-column-missing = Esta sessão não tem { $column }. Clique para ver o motivo e como ligar.
service-help-title = Sem { $column } nesta sessão
service-help-failed = A conexão tem VNC, mas a tela não abriu:
service-help-failed-hint = Se a máquina não tem VNC, desmarque VNC no editor da conexão para ele não ser tentado de novo.
service-help-ssh-failed = A conexão tem login SSH, mas o SSH não abriu:
service-help-ssh-failed-hint = A tela foi aberta direto na porta do VNC, sem o túnel. Se a máquina não tem servidor SSH, desmarque SFTP e SSH no editor da conexão.
service-help-login-refused = O servidor recusou o login SSH:
service-help-login-refused-hint = A tela foi aberta direto na porta do VNC, sem o túnel. Corrija o login e a sessão reconecta com terminal e arquivos.
service-help-login = Corrigir o login…
service-help-partial = Esta sessão foi aberta só com parte dos serviços da conexão. Reconecte para abrir todos.
service-help-unchecked = Esta conexão tem login SSH, mas { $column } está desmarcado nela.
service-help-no-login = SFTP e terminal usam um login SSH, que esta conexão não tem. A máquina precisa de um servidor SSH no ar; no Windows é o recurso opcional “Servidor OpenSSH”.
service-help-no-vnc = Esta conexão não tem VNC. A máquina precisa de um servidor VNC no ar, na porta 5900 por padrão.
service-help-quick = Conexão rápida: o host abre de novo, em outra aba, com o que faltava.
service-help-add = Adicionar { $column }…
service-help-add-login = Adicionar login SSH…
service-help-reconnect = Reconectar
session-grab-chip = Captura total · { $key } libera
session-grab-partial-chip = Sem atalhos do sistema · { $key } libera
session-view-only-chip = Só ver
session-view-only-chip-hint = Mouse e teclado não chegam ao servidor
session-view-only-on = Só ver: ligado. Mouse e teclado não chegam ao servidor.
session-view-only-off = Só ver: desligado. Ligue para olhar sem mexer.
session-fit = Ajustar
session-scale = Escala

login-title = Entrar em { $name }
login-missing-user = {"Falta o usuário para entrar em "}
login-missing-password = {"Falta a senha para entrar em "}
login-missing-both = {"Falta o usuário e a senha para entrar em "}
login-user = Usuário
login-password = Senha
login-keep = Guardar a senha no cofre
login-user-saved = O usuário fica salvo na conexão.
login-inherited = Login herdado do grupo { $group }. A senha digitada aqui vale só para esta conexão.
login-refused = { $host } recusou o usuário ou a senha{ $tries ->
    [1] {""}
   *[other] {" "}({ $tries }ª tentativa)
}. Nada foi guardado. Confira e tente de novo.
app-settings-restored = Configurações restauradas.
app-layout-restored = Layout padrão restaurado.
app-check-busy = Espere terminar a verificação { $what }.
app-check-scope-all = de todas as conexões
app-check-scope-group = de { $group }
app-check-empty = Nada para verificar aqui.
app-check-cancelled = Verificação cancelada: { $done } de { $total } prontas.
app-check-pictures = { $taken ->
    [one] { $taken } imagem atualizada.
   *[other] { $taken } imagens atualizadas.
}
app-check-pictures-missed = { $taken ->
    [one] { $taken } imagem atualizada
   *[other] { $taken } imagens atualizadas
}; { $missed ->
    [one] { $missed } falhou
   *[other] { $missed } falharam
}: { $reasons }.
app-check-pictures-host-key = Para a chave de host, abra a máquina uma vez e aceite a chave, ou escolha "Aceitar e gravar" em Configurações > Conexão.
app-picture-no-secret = { $count } sem senha ou credencial
app-picture-host-key = { $count } com chave de host desconhecida ou mudada
app-picture-login-refused = { $count } com login SSH recusado
app-picture-vnc-refused = { $count } com senha VNC recusada
app-picture-no-reply = { $count } sem resposta a tempo
app-picture-down = { $count } fora do ar na verificação
app-picture-other = { $count } por outro motivo (ver o log)

session-jump-hint = SSH, SFTP e o túnel do VNC passam pelo salto { $jump } ({ $host }:{ $port }). Se o salto cair, esta sessão cai junto.
session-vnc-tunnel = VNC pelo túnel SSH
session-vnc-tunnel-hint = A tela VNC (porta { $vnc } em { $host }) passa cifrada dentro da conexão SSH (porta { $ssh }). Nenhuma porta VNC fica exposta na rede.
session-vnc-tunnel-jump-hint = A tela VNC (porta { $vnc } em { $host }) passa cifrada dentro da conexão SSH (porta { $ssh }), que por sua vez passa pelo salto { $jump }. Nenhuma porta VNC fica exposta na rede.
session-vnc-encrypted = VNC cifrado ({ $security })
session-vnc-encrypted-hint = VNC direto na porta { $vnc } de { $host }, cifrado pelo próprio VNC ({ $security }).
session-vnc-direct = VNC direto, sem cifra
session-vnc-direct-hint = VNC direto na porta { $vnc } de { $host }, sem a cifra do SSH. Use só em rede confiável.
session-ports = Portas
session-ports-active = Portas · { $count } { $count ->
    [one] ativa
   *[other] ativas
}
session-ports-hint = Encaminhamentos de porta desta sessão
session-summary = { $host } · ligada há { $uptime } · disco { $used } de { $size }
session-summary-hint = Lido ao entrar por SSH:
ports-title = Portas de { $name }
ports-route = Tudo passa cifrado pela conexão SSH com { $host }. Ao desconectar, todos param.
ports-route-jump = Tudo passa cifrado pela conexão SSH com { $host }, que passa pelo salto { $jump }. Ao desconectar, todos param.
ports-empty = Nenhum encaminhamento. Os fixos ficam no cadastro da conexão.
ports-active = ativo
ports-starting = iniciando
ports-stopped = parado
ports-local = local
ports-remote = remoto
ports-stop = Parar
ports-start = Iniciar
ports-remove = Tirar { $forward } da lista
ports-adhoc = Avulso, só nesta sessão
ports-adhoc-mark = · só nesta sessão
ports-kind-local = Local -L
ports-kind-remote = Remoto -R
ports-port = porta
ports-range = Portas vão de 1 a 65535.
ports-no-host = Informe o host de destino.
ports-fixed = Os fixos, que iniciam ao conectar, ficam no cadastro.
ports-edit = Editar a conexão…
ports-tip-local = Local: a porta { $listen } deste computador leva a { $host }:{ $port } visto de { $name }.
ports-tip-remote = Remoto: a porta { $listen } de { $name } leva a { $host }:{ $port } visto deste computador.
ports-start-failed = Encaminhamento { $forward } não iniciou: { $error }.
session-via = via { $jump }
app-maximize-column = Maximizar a coluna { $column } (duplo clique na barra)
app-restore-column = Restaurar o layout anterior (duplo clique na barra)
app-copy-path = Copiar caminho
session-column-more = Mais ações desta coluna
session-monitor = Monitor
session-keys = Teclas
session-keys-hint = Enviar Ctrl+Alt+Del, Ctrl+Alt+F1 a F7, Alt+Tab, Super e Print Screen
session-keys-more = Teclas especiais…
session-keys-head = Enviar ao servidor
session-keys-console = Ctrl+Alt+F1 a F7: trocar de console
session-view-only = Só ver, sem mexer
session-clipboard = Área de transferência sincronizada
session-clipboard-on = Área de transferência sincronizada: ligada. O que você copia aqui chega ao servidor e vice-versa.
session-clipboard-off = Área de transferência: desligada. Nada é trocado com o servidor.
session-snapshot = Guardar uma imagem da tela (PNG)
session-snapshot-saved = Imagem salva em { $path }
session-snapshot-failed = Imagem da tela não salva: { $error }
session-snapshot-no-dir = sem pasta pessoal
session-keys-print = Print Screen
session-read-only = somente leitura
session-info-hint = Informações e observações da conexão
session-info-host = Host
session-info-ports = Portas
session-info-user = Usuário
session-info-auth = Autenticação
session-info-auth-key = chave { $path }
session-info-auth-password = senha do cofre
session-info-forwards = Encaminhamentos
session-info-jump = Salto
session-info-group = Grupo
session-info-tags = Tags
session-info-notes = Observações
session-info-no-notes = Nenhuma. Edite a conexão para anotar.
session-info-edit = Editar a conexão…
session-head-more = Mais dados desta sessão
session-layout = Layout
session-layout-hint = Layout desta sessão
session-layout-default = Usar este layout como padrão
session-layout-pin = Fixar layout desta conexão
session-layout-reset = Voltar ao layout padrão
session-layout-default-done = Layout padrão: SFTP com { $sftp } px e SSH com { $ssh } px nas próximas sessões.
session-layout-pinned = Layout fixado: { $name } abre sempre com estas colunas e larguras.
session-layout-unpinned = { $name } volta a abrir com o layout padrão.
session-column-failed = A sessão não conectou: { $column } não está aberto
session-quick = Conexão rápida, não salva
session-quick-save = Salvar no catálogo
tab-hint = { $name } · { $host } · { $state ->
    [connecting] Conectando
    [reconnecting] Reconectando
    [failed] Não conectou
    [lost] Desconectada
   *[connected] Conectada
}
session-state-connecting = Conectando
connecting-now = conectando…
connecting-waiting = aguardando
connecting-jump = Salto { $jump }
connecting-target = Destino { $name }
connecting-via-jump = { $address } pelo salto
failure-step-target = Destino
failure-step-state = { $cause ->
    [timeout] tempo esgotado em { $seconds } s
    [refused] conexão recusada
    [auth] login recusado
    [address] endereço não encontrado
   *[other] falhou às { $time }
}
tab-menu-reconnect = Reconectar
tab-menu-duplicate = Duplicar a sessão
tab-menu-save = Salvar no catálogo…
tab-menu-close-others = Fechar as outras
tab-menu-window = Mover para nova janela
tab-menu-back = Voltar para a janela principal
tab-drag-new-window = Solte para abrir numa janela própria
tabs-away = { $count ->
    [one] 1 sessão em outra janela
   *[other] { $count } sessões em outras janelas
}
tabs-away-title = Em outras janelas
window-close-title = { $count ->
    [one] Fechar a janela da sessão?
   *[other] Fechar a janela das { $count } sessões?
}
window-close-body = { $count ->
    [one] A sessão pode voltar para a janela principal, sem reconectar, ou ser desconectada.
   *[other] As sessões podem voltar para a janela principal, sem reconectar, ou ser desconectadas.
}
window-close-all = { $count ->
    [one] Desconectar
   *[other] Desconectar as { $count }
}
quit-windows-title = Fechar o trinect?
quit-windows-body = { $windows ->
    [one] Uma janela de sessão está aberta, com { $count ->
        [one] 1 sessão
       *[other] { $count } sessões
    }. Fechar o trinect desconecta todas as sessões.
   *[other] { $windows } janelas de sessão estão abertas, com { $count } sessões. Fechar o trinect desconecta todas as sessões.
}
quit-windows-close = Fechar tudo
session-window-title = { $name }: trinect
app-catalog-file = Arquivo
quick-title = Conexão rápida a { $host }
quick-user = Usuário
quick-auth = Autenticação
quick-auth-password = Senha
quick-auth-key = Chave
quick-auth-agent = Agente SSH
quick-password = Senha
quick-key = Arquivo da chave
quick-nothing-saved = Nada daqui é salvo. Para guardar, use “Salvar no catálogo” depois de entrar.
quick-kind = Abrir
quick-kind-hint = O que abrir nesta máquina
quick-kind-shell = Terminal e arquivos
quick-kind-screen = Tela
quick-kind-both = Os dois
quick-detect-testing = Testando as portas { $ssh } (SSH) e { $vnc } (VNC)…
quick-detect-found = SSH na porta { $ssh } { $ssh_state ->
        [open] responde
       *[closed] não responde
    }, VNC na { $vnc } { $vnc_state ->
        [open] responde
       *[closed] não responde
    }.
quick-vnc-port = Porta VNC
quick-vnc-password-hint = Deixe vazia se a tela não pede senha.
quick-refused = { $host } recusou o login de { $user }. Nada foi guardado. Confira e tente de novo.
close-title = Desconectar { $name }?
close-stops = Desconectar interrompe:
close-no-ask = Não perguntar de novo para esta sessão
close-stay = Continuar conectado
browse = Procurar…
browse-file-title = Escolher arquivo
browse-save-title = Salvar como
browse-folder-title = Escolher pasta
link-invalid = Link não reconhecido: { $link }
link-secret = O link traz "{ $param }". Senha, chave e token não vão em link; nada foi aberto.
link-bad-port = Porta inválida no link: { $port }
link-bad-services = Serviços inválidos no link: "{ $services }". Use ssh, sftp e vnc.
link-no-host = O link não diz qual máquina abrir: falta host ou id.
link-unknown-id = A conexão do link não está no catálogo.
link-review = Aberto por um link: confira { $host } e conecte.
