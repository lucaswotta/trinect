# terminal
terminal-tab-title = { $number } { $title }
terminal-tab-closed = { $title } (encerrado)
terminal-close-tab = Fechar o terminal
terminal-new-tab = Novo terminal na mesma conexão
terminal-log = Log
terminal-log-recording = Gravando em { $path }. Clique para parar.
terminal-log-hint = Gravar a saída deste terminal em arquivo de texto
terminal-search = buscar
terminal-search-shortcut = Ctrl+Shift+F
terminal-no-tabs = Use + na barra para abrir um.
terminal-opening = Abrindo o terminal…
terminal-no-log-dir = sem pasta de dados para o log
terminal-log-not-created = log não criado em { $dir }: { $error }
terminal-log-interrupted = Log interrompido ({ $path }): { $error }
terminal-log-header = # { -app-name }: { $name }, início { $stamp } UTC
terminal-not-opened = Terminal não aberto: { $error }
terminal-connection-lost = Conexão perdida: { $error }
terminal-shell-exited-code = Shell encerrado (código { $code })
terminal-shell-exited = Shell encerrado
terminal-link-hint-url = Ctrl+clique abre { $url } no navegador
terminal-link-hint-host = Ctrl+clique oferece conexão rápida a { $host }
terminal-search-hint = Buscar no histórico
terminal-search-previous = Anterior (Shift+Enter)
terminal-search-next = Próxima (Enter)
terminal-search-close = Fechar a busca (Esc)
terminal-search-not-found = nada encontrado
terminal-quick-connect = Conexão rápida a { $host }
terminal-copy = Copiar
terminal-more-tabs = { $count ->
    [one] Mais 1 terminal
   *[other] Mais { $count } terminais
}

## Executar em várias máquinas
multi-title = Executar em várias máquinas
multi-group-menu = Executar em várias…
multi-session-lost = caiu
multi-step-targets = Destinos
multi-step-command = Comando
multi-step-review = Revisão
multi-step-result = Resultado
multi-pick-in = Escolher em
multi-source-sessions = Sessões abertas
multi-source-groups = Grupos
multi-all-open = Todas as abertas
multi-all-groups = Todas dos grupos
multi-groups-filter = Filtrar grupos
multi-groups-all = Marcar todos
multi-groups-none = Desmarcar todos
multi-groups-marked = { $count ->
    [0] nenhum grupo marcado
    [one] 1 grupo marcado
   *[other] { $count } grupos marcados
}
multi-none = Nenhuma
multi-no-ssh = Nenhuma conexão com SSH aqui.
multi-picked = { $count ->
    [0] Nenhuma máquina marcada
    [one] 1 máquina marcada
   *[other] { $count } máquinas marcadas
}
multi-picked-outside = , { $count } de fora desta lista
multi-only-ssh = . Só conexões com SSH aparecem.
multi-ended-hint = A sessão { $reason }: não entra no envio
multi-channel-note = O comando roda num canal à parte em cada máquina; não mexe no terminal de nenhuma sessão aberta.
multi-placeholder = Ex.: df -h /
multi-danger-note = sudo, rm, reboot e afins pedem confirmação na revisão.
multi-danger-bold = Comando perigoso: contém{" "}
multi-danger-step2 = . Na revisão, você vai digitar o número de máquinas para confirmar.
multi-danger-review = . Pode parar serviços, apagar dados ou reiniciar as máquinas.
multi-saved = Comandos salvos
multi-next-command = Próximo: comando
multi-next-review = Próximo: revisar
multi-run = { $count ->
    [one] Executar em 1 máquina
   *[other] Executar em { $count } máquinas
}
multi-back = Voltar
multi-other-command = Outro comando
multi-review-run = Vai executar{" "}
multi-review-as = {" "}como{" "}
multi-review-on = {" "}em{" "}
multi-review-names-more = { $names } e mais { $count }
multi-review-show-all = Ver todas
multi-review-hide-all = Ocultar a lista
multi-trust-new-keys = Aceitar e gravar as chaves de host de máquinas nunca acessadas, só neste lote
multi-trust-new-keys-hint = Não muda a configuração "Chave de host nova". Cada chave gravada vai para o log; uma chave diferente da gravada continua bloqueando.
multi-machines = { $count ->
    [one] 1 máquina
   *[other] { $count } máquinas
}
multi-order = Ordem
multi-serial = Em série
multi-parallel = Em paralelo
multi-stop-on-fail = Parar na primeira falha
multi-timeout = Tempo limite por máquina
multi-serial-hint = Uma máquina por vez, na ordem da lista.
multi-parallel-hint = Todas ao mesmo tempo, até { $max } por vez; uma falha não interrompe as outras.
multi-confirm = Confirmar
multi-type-count = Digite { $count }
multi-type-hint = Digite { $count }, o número de máquinas, para liberar o botão.
multi-sudo-legend = Senha do sudo
multi-sudo-password = Senha
multi-nopasswd = As máquinas não pedem senha (NOPASSWD)
multi-sudo-hint = Respondida em cada máquina só quando o sudo pedir, como { $users }. Nunca é guardada.
multi-mode-serial = em série
multi-mode-parallel = em paralelo
multi-waiting = na fila
multi-connecting = conectando
multi-running = em andamento
multi-ok = saída 0
multi-failed-code = falhou, saída { $code }
multi-failed-nocode = falhou, sem código de saída
multi-failed-timeout = falhou, tempo esgotado
multi-interrupted = interrompida, pode ter seguido na máquina
multi-output-cut = Saída cortada: { $kb } KB do início ficaram de fora.
multi-skipped = não executado
multi-show-output = Ver a saída
multi-hide-output = Esconder a saída
multi-progress = Executando: { $done } de { $total } prontas.
multi-summary = { $ok } ok, { $failed } com falha
multi-summary-skipped = { $count ->
    [one] , 1 não executada
   *[other] , { $count } não executadas
}
multi-retry = Repetir nas que falharam
multi-copy-report = Copiar relatório
multi-report-copied = Relatório copiado: uma linha por máquina com saída e tempo.
multi-stop-question = { $count ->
    [one] 1 máquina ainda está executando. Parar?
   *[other] { $count } máquinas ainda estão executando. Parar?
}
multi-keep-running = Continuar
multi-stop = Parar
multi-no-ssh-login = A conexão não tem login SSH.
multi-kind = O que fazer
multi-kind-command = Rodar comando
multi-kind-fetch = Baixar arquivo
multi-fetch-note = O caminho passa pelo shell de cada máquina: $(date +%F) ou * chegam ao log do dia. Cada arquivo encontrado é baixado.
multi-fetch-placeholder = Ex.: /var/log/pdv/$(date +%Y%m%d).log
multi-fetch-to = Baixar para
multi-fetch-pick = Escolher pasta…
multi-fetch-layout = Cada máquina grava em <grupo>/<nome>/ dentro da pasta, com o SHA-256 de cada arquivo no resultado; um arquivo que já existe fica, e o novo ganha um número.
multi-fetch-run = { $count ->
    [one] Baixar de 1 máquina
   *[other] Baixar de { $count } máquinas
}
multi-fetch-none = Nenhum arquivo em { $path }.
multi-review-fetch = Vai baixar{" "}
multi-review-fetch-to = Para { $folder }, numa pasta <grupo>/<nome> por máquina.
multi-error-with-vault = { $error } ({ $vault })
terminal-commands = Comandos
terminal-commands-hint = Comandos salvos
terminal-commands-all = Todas as conexões
terminal-commands-paste = cola: { $command }
terminal-commands-paste-hint = Cola no prompt sem executar: { $command }
terminal-commands-none = Nenhum comando para esta conexão.
terminal-commands-edit = Editar comandos…
terminal-multi = Em várias…
terminal-multi-hint = Executar um comando em várias máquinas, com revisão antes de enviar
terminal-confirm-title = Confirmar o comando
terminal-confirm-question = Executar { $command } em { $name }?
terminal-confirm-marked = Este comando está marcado para pedir confirmação.
terminal-confirm-contains = Contém{" "}
terminal-confirm-danger = : pode parar o serviço, apagar dados ou reiniciar a máquina.
terminal-confirm-run = Executar em { $name }
terminal-tab-shell = shell
terminal-tab-hint = Terminal { $number }: { $title }
terminal-column-more = Mais ações desta coluna
terminal-log-recording-label = Gravando
terminal-log-start = Gravar log
terminal-log-stop = Parar a gravação do log
terminal-log-saved = Log salvo em { $path }
terminal-search-button = Buscar no histórico ({ $key })
terminal-no-tabs-title = Nenhum terminal aberto
terminal-search-placeholder = Buscar no histórico deste terminal
terminal-search-count = { $index } de { $total }
terminal-paste = Colar
terminal-select-all = Selecionar tudo
terminal-clear = Limpar
terminal-log-start-menu = Gravar log
ssh-error-key = chave: { $error }
ssh-error-key-needs-passphrase = a chave privada pede frase-senha
ssh-error-timeout = tempo esgotado ao conectar em { $address }
ssh-error-host-key-changed = a chave do host { $host } mudou: oferecida { $offered }, registrada { $recorded }; conexão recusada
ssh-error-host-key-rejected = chave do host { $host } recusada
ssh-error-host-certificate = certificado de host não suportado
ssh-error-no-known-hosts = sem arquivo known_hosts: defina HOME ou APPDATA
ssh-error-refused = o servidor recusou abrir { $what }
ssh-error-jump = salto { $via }: { $error }
ssh-error-port-in-use = porta { $port } já em uso
ssh-error-auth-failed = autenticação recusada para { $user }; tentado: { $tried }
ssh-attempt-agent-not-set = SSH_AUTH_SOCK não definido
ssh-attempt-agent-unavailable = agent indisponível ({ $reason })
ssh-attempt-key-unreadable = chave { $path } não lida: { $reason }
ssh-attempt-key-refused = chave { $path } recusada
ssh-attempt-password-refused = senha recusada
ssh-attempt-keyboard-interactive-refused = keyboard-interactive recusado
ssh-attempt-agent-keys-refused = agent sem chave aceita
ssh-attempt-ended-by-server = o servidor encerrou a conexão: tentativas demais (MaxAuthTries)
ssh-attempt-no-credentials = nenhuma credencial informada
