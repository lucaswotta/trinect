# vnc
vnc-retrying = Tentando de novo…
vnc-font-not-read = fonte { $path } não lida: { $error }
vnc-username-required = o servidor pede usuário e senha. Preencha o usuário em Editar > VNC
vnc-proprietary-security = o servidor só aceita a autenticação própria da RealVNC (tipos { $types }), que o { -app-name } não implementa. Ative “VNC password” na autenticação do RealVNC Server ou abra pelo RealVNC Viewer
vnc-server-key-rejected = chave RSA do servidor VNC { $host } recusada
vnc-server-key-changed = a chave RSA do servidor VNC { $host } mudou desde a última conexão; conexão recusada
vnc-server-key-untrusted = a chave RSA do servidor VNC mudou durante a sessão; conexão encerrada
vnc-cut-text-too-long = A máquina remota copiou { $size } MB de texto, mais que o 1 MB que a área de transferência aceita do VNC. A área de transferência local ficou como estava.
vnc-error-connection-refused = a máquina recusou a conexão: nenhum servidor VNC escuta nesta porta. Confira a porta VNC em Editar > VNC
vnc-error-closed = o servidor VNC fechou a conexão
vnc-error-io = erro de conexão: { $error }
vnc-error-not-rfb = o serviço nesta porta não é um servidor VNC (respondeu “{ $greeting }”). Confira a porta VNC em Editar > VNC
vnc-error-refused = o servidor VNC recusou a conexão: { $reason }
vnc-error-no-security = o servidor não oferece nenhuma autenticação que o { -app-name } suporte (tipos { $types })
vnc-error-password-required = o servidor pede senha. Salve a senha VNC em Editar > VNC
vnc-error-auth-failed = senha VNC recusada
vnc-error-auth-failed-reason = o servidor recusou o login: { $reason }
vnc-error-credential-too-long = o usuário ou a senha VNC é longo demais para o tipo de segurança do servidor: o RSA-AES aceita até 255 bytes em cada um, o MS-Logon II até 255 bytes de usuário e 63 de senha, o Apple Remote Desktop até 63 em cada um
vnc-error-tls = falha no TLS: { $detail }
vnc-error-ca-required = o servidor só aceita VeNCrypt com certificado X509. Preencha o certificado da CA em Editar > VNC
vnc-error-invalid-ca = o certificado da CA definido em Editar > VNC não pôde ser lido: { $detail }
vnc-error-certificate-rejected = o certificado do servidor não foi assinado pela CA configurada ou é de outro nome ({ $detail }); conexão recusada
vnc-error-plain-without-ca = o servidor só oferece TLSPlain, que mandaria a senha a um servidor cujo certificado não é conferido. Preencha o certificado da CA em Editar > VNC para usar X509Plain
vnc-error-anonymous-tls = o servidor pede TLS anônimo para { $subtype }, que o { -app-name } não implementa. Dê ao servidor um certificado X509 e preencha a CA em Editar > VNC, ou use o túnel SSH
vnc-error-timeout = o servidor VNC parou de responder
vnc-error-protocol = o servidor VNC mandou dados fora do protocolo ({ $detail })
vnc-error-rsa-aes-withdrawn = o servidor, cuja chave RSA-AES está salva, deixou de oferecer RSA-AES (ofereceu os tipos { $types }); pode haver alguém respondendo no lugar dele, e nenhuma senha foi enviada. Se a troca no servidor foi intencional, remova a chave em Configurações > Chaves de host salvas
vnc-error-encryption-withdrawn = ao reconectar, o servidor deixou de oferecer a segurança cifrada com que a sessão abriu; pode haver alguém respondendo no lugar dele. A sessão foi encerrada sem mandar a senha
vnc-error-ms-logon-without-tunnel = o servidor só oferece MS-Logon II, cuja troca de chaves deixa qualquer um no caminho ler a conta do Windows. Conecte por um túnel SSH para usá-lo; nada foi enviado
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
wall-head-summary = { $summary } · limite { $max }
wall-head-hint = Cada tela é uma conexão VNC aberta só para olhar
wall-cost-short = cerca de { $kb } KB/s
wall-cost-hint = Estimativa com JPEG médio de { $kb } KB por quadro
wall-cost-total = cerca de { $kb } KB/s, { $total } KB/s somando todos os murais
wall-name = Mural { $number }
wall-ask-target = Destino
wall-ask-target-new = Mural novo
wall-ask-target-open = { $name }, cabem mais { $room }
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
wall-tab = { $name } · { $count }
wall-tab-hint = { $name }: { $summary }
wall-tab-close = { $count ->
    [one] Fechar o mural e desconectar a tela
   *[other] Fechar o mural e desconectar as { $count } telas
}
wall-status = { $name }: { $summary }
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

vnc-files-hint = Arquivos do computador remoto: enviar e baixar pelo VNC
vnc-files-menu = Arquivos do computador remoto
vnc-files-title = Arquivos
vnc-files-title-via = Arquivos ({ $channel })
vnc-files-close = Fechar o painel de arquivos
vnc-files-unsupported = Este servidor VNC não recebe arquivos. Só UltraVNC e TightVNC transferem arquivos pelo VNC; para os outros, use o SFTP de uma conexão SSH.
vnc-files-refused = O servidor VNC está com a transferência de arquivos desligada, ou a sessão entrou só para ver. Ligue a transferência nas opções do servidor ou use o SFTP de uma conexão SSH.
vnc-files-no-folders = { $count ->
    [one] A pasta { $name } não foi enviada: o VNC envia arquivos, não pastas. Use o SFTP para pastas.
   *[other] { $count } pastas não foram enviadas: o VNC envia arquivos, não pastas. Use o SFTP para pastas.
}
vnc-files-drop = Solte para enviar para { $folder }
vnc-files-drop-sftp = Solte para enviar pelo SFTP para { $folder }
vnc-files-via-sftp = Este servidor VNC não recebe arquivos. O que for solto ou colado na tela vai pelo SFTP desta conexão para { $folder }.
vnc-files-send = Enviar arquivos…
vnc-files-send-hint = Também dá para arrastar arquivos para a tela ou colar com Ctrl+V
vnc-files-send-title = Enviar para { $folder }
vnc-files-up = Pasta acima
vnc-files-refresh = Atualizar
vnc-files-home = Área de Trabalho do servidor
vnc-files-drives = Unidades
vnc-files-empty = Pasta vazia
vnc-files-list-failed = Não foi possível abrir a pasta: { $error }
vnc-files-open-hint = Abrir a pasta
vnc-files-download-hint = Baixar para a pasta de downloads
vnc-files-transfers = Transferências
vnc-files-clear = Limpar
vnc-files-sent = Enviado para { $folder }
vnc-files-received = Concluído, { $size } na pasta de downloads
vnc-files-rejected = o servidor recusou o arquivo
vnc-files-inaccessible = o servidor não deixa ler esta pasta
vnc-files-lost = a conexão VNC caiu
vnc-files-no-answer = o servidor não respondeu
vnc-files-too-large = a pasta tem itens demais para listar
