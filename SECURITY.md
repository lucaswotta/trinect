# Política de segurança

O Trinect guarda senhas no cofre do sistema, aceita chaves de host e abre túneis SSH. Uma falha relatada numa issue pública fica visível para todos antes da correção; por isso, relate em privado.

## Versões com correção

| Versão | Recebe correção de segurança |
|--------|------------------------------|
| 1.0.x  | Sim |
| < 1.0  | Não; atualize para a 1.0 |

A correção sai numa versão 1.0.x nova, publicada em [Releases](https://github.com/lucaswotta/trinect/releases).

## Como relatar

Use o relato privado do GitHub: aba [Security](https://github.com/lucaswotta/trinect/security), botão "Report a vulnerability". Só o mantenedor vê o relato.

Inclua:

- a versão e o sistema, que aparecem em Configurações > Sobre;
- o que um atacante consegue fazer e em que posição ele precisa estar (na rede, no servidor remoto, na mesma máquina);
- os passos para reproduzir e, se houver, o trecho do log (`trinect.log`, na pasta indicada em Configurações > Sobre) sem senhas nem nomes de host internos.

Não abra issue pública nem discussão sobre a falha antes da versão corrigida.

## Prazos

- Confirmação do recebimento: até 7 dias.
- Avaliação, com a gravidade e o plano de correção: até 14 dias.
- Versão corrigida: até 90 dias depois do relato. Quando a correção sai, o aviso (GitHub Security Advisory) é publicado com crédito a quem relatou, se a pessoa quiser.

## Escopo

Contam como falha de segurança, entre outras:

- senha gravada fora do cofre do sistema (no `catalog.toml`, no log, na linha de comando de outro processo);
- conexão aceita com chave de host alterada sem o diálogo de confirmação, ou com chave desconhecida quando "Chave de host nova" está em "Perguntar" ou quando é a chave RSA-AES de um servidor VNC;
- tráfego VNC sem criptografia quando a barra da sessão indica conexão criptografada;
- servidor SSH, VNC ou SFTP malicioso que consiga travar, ler ou gravar arquivos locais fora do que o usuário pediu.

Falhas das dependências (`russh`, `rustls`, `ring`, `rsa` e outras) também podem ser relatadas aqui; o CI confere os avisos do RustSec com `cargo deny`.
