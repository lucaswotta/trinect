# vnc
vnc-retrying = Tentando de novo…
vnc-font-not-read = fonte { $path } não lida: { $error }
vnc-username-required = o servidor pede usuário e senha. Preencha o usuário em Editar > VNC
vnc-proprietary-security = o servidor só aceita a autenticação própria da RealVNC (tipos { $types }), que o { -app-name } não implementa. Ative “VNC password” na autenticação do RealVNC Server ou abra pelo RealVNC Viewer
vnc-server-key-rejected = chave RSA do servidor VNC { $host } recusada
vnc-server-key-changed = a chave RSA do servidor VNC { $host } mudou desde a última conexão; conexão recusada
vnc-server-key-untrusted = a chave RSA do servidor VNC mudou durante a sessão; conexão encerrada
# wall
wall-batch = Abrir no mural
wall-batch-hint = Acompanhar as telas ao vivo, até { $max }
wall-no-vnc = Nenhuma das escolhidas tem tela (VNC).
wall-already-in = Essas telas já estão no mural.
wall-down-at = fora do ar às { $at }
wall-ask-title = Abrir no mural
wall-ask-add-title = Adicionar ao mural
wall-ask-note = Cada tela marcada abre uma conexão VNC ao vivo, só para olhar. Tudo desconecta ao fechar o mural. O mural mostra até { $max } telas.
wall-ask-note-add = Cada tela marcada abre uma conexão VNC ao vivo, só para olhar. Tudo desconecta ao fechar o mural. Cabem mais { $room } (limite de { $max }).
wall-ask-filter = Filtrar por nome, endereço ou tag
wall-ask-no-match = Nenhuma tela com esse filtro.
wall-ask-check-all = Marcar todas
wall-ask-check-all-hint = Marca as mostradas, na ordem, até o limite de { $max } telas
wall-ask-check-up = Só as no ar
wall-ask-check-up-hint = Marca só as que responderam na última verificação
wall-ask-range-hint = Shift+clique marca ou desmarca o intervalo desde o último clique
wall-ask-uncheck-all = Desmarcar todas
wall-ask-uncheck-all-hint = Desmarca as mostradas
wall-ask-limited = Nem todas couberam: ficaram marcadas as primeiras até o limite de { $max } telas.
wall-ask-skipped = { $count ->
    [one] 1 sem tela (só SSH) ou já no mural ficou de fora.
   *[other] { $count } sem tela (só SSH) ou já no mural ficaram de fora.
}
wall-ask-over = { $total } telas passam do limite de { $max }. Desmarque { $extra }.
wall-ask-cost = { $total ->
    [1] 1 conexão aberta
   *[other] { $total } conexões abertas
} ao mesmo tempo, { $rate } quadro/s cada: cerca de { $kb } KB/s de rede.
wall-ask-down = { $count ->
    [1] 1 marcada estava fora do ar ou sem conectar: a tela pode ficar em “Sem resposta”.
   *[other] { $count } marcadas estavam fora do ar ou sem conectar: as telas podem ficar em “Sem resposta”.
}
wall-ask-open-none = Abrir
wall-ask-open = Abrir { $count ->
    [1] 1 tela
   *[other] { $count } telas
}
wall-ask-add = Adicionar { $count ->
    [1] 1 tela
   *[other] { $count } telas
}
wall-half = 0,5
wall-rate = { $rate } quadro/s
wall-rate-label = Taxa
wall-title = Mural
wall-head-summary = { $summary } · limite { $max }
wall-head-hint = Cada tela é uma conexão VNC aberta só para olhar
wall-cost-short = cerca de { $kb } KB/s
wall-cost-hint = Estimativa com JPEG médio de { $kb } KB por quadro
wall-add-screen = Tela
wall-add-title = Adicionar ao mural
wall-all-in = Todas as telas já estão no mural.
wall-full = O mural já está no limite de { $max } telas
wall-close = Fechar o mural
wall-close-hint = { $count ->
    [one] Desconecta a tela
   *[other] Desconecta as { $count } telas
}
wall-closed = Mural fechado: { $count ->
    [1] 1 tela desconectada.
   *[other] { $count } telas desconectadas.
}
wall-screens = { $count ->
    [1] 1 tela
   *[other] { $count } telas
}
wall-live-count = { $count } ao vivo
wall-connecting-count = { $count } conectando
wall-failed-count = { $count } com falha
wall-tab = Mural · { $count }
wall-tab-hint = Mural: { $summary }
wall-tab-close = { $count ->
    [one] Fechar o mural e desconectar a tela
   *[other] Fechar o mural e desconectar as { $count } telas
}
wall-status = Mural: { $summary }
wall-state-connecting = Conectando
wall-state-live = Ao vivo · { $rate } q/s
wall-state-failed = Falhou
wall-connecting = Conectando…
wall-reason-vnc-no-reply = Servidor VNC sem resposta
wall-reason-closed = Conexão encerrada pelo servidor VNC
wall-reason-password-missing = Sem senha VNC salva
wall-reason-password-refused = Senha VNC recusada
wall-reason-group-password-refused = Senha VNC do grupo recusada
wall-reason-ssh-login = Login SSH recusado
wall-reason-host-key = Chave do host recusada ou mudada
wall-reason-no-route = Sem rota até o host
wall-reason-other = Falha ao conectar
wall-retry-in = Nova tentativa em { $seconds } s ({ $attempt } de { $max })
wall-retry = Tentar de novo
wall-cell-hint = { $name } · { $host } · clique duplo abre a sessão completa
wall-focus = Ampliar no mural
wall-unfocus = Voltar ao mural
wall-open = Abrir a sessão completa de { $name } (clique duplo)
wall-remove = Tirar { $name } do mural (desconecta esta tela)
wall-ssh-error = SSH: { $error }
wall-closed-by-server = Conexão encerrada pelo servidor
wall-error-with-vault = { $error } ({ $vault })
