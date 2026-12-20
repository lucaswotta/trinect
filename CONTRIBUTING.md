# Como contribuir

## Issues

Issues e pull requests são escritos em português do Brasil. Um bug abre com o modelo "Bug", que pede a versão, o sistema e o log; uma ideia abre com o modelo "Melhoria". Falha de segurança não vai para issue: siga o [SECURITY.md](SECURITY.md).

## Compilar

Requer Rust 1.95 ou mais novo e, no Linux, as bibliotecas de desenvolvimento de Wayland, X11 e OpenGL (`libwayland-dev`, `libxkbcommon-dev`, `libgl-dev` no Debian).

```bash
cargo build
cargo run -p trinect
```

O workspace tem três crates: `trinect-rfb` (cliente VNC), `trinect-ssh` (SSH e SFTP sobre `russh`) e `trinect` (o aplicativo `egui`).

## Verificações

O CI roda estas três no Linux e no Windows; um pull request só entra com as três passando:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Teste que depende de caminho, separador ou plataforma precisa passar nos dois sistemas; use `cfg` quando a regra for de um só. Correção de bug traz teste de regressão na suíte existente, de preferência contra os servidores falsos de `crates/trinect-rfb/tests` e `crates/trinect-ssh/tests` (`sftp_fake.rs` para o SFTP).

Todo bloco `unsafe` tem antes um comentário `// SAFETY:` que diz por que a chamada é segura. O clippy recusa o bloco sem ele (`undocumented_unsafe_blocks`, no `Cargo.toml` da raiz).

O CI também roda `cargo deny check` (avisos do RustSec, licenças e origens das dependências, configurados em `deny.toml`). Dependência com licença fora da lista de `deny.toml` precisa de motivo no pull request.

## Testes contra OpenSSH

Os testes ignorados falam com OpenSSH de verdade, em contêineres. O CI os roda no workflow `openssh.yml`; para rodar na sua máquina, com Docker:

```bash
docker build -t trinect-sshd crates/trinect-ssh/tests/docker
docker run -d --name trinect-sshd -p 127.0.0.1:2222:22 trinect-sshd
docker network create --internal trinect-f3
docker run -d --name trinect-f3-target --network trinect-f3 trinect-sshd
docker run -d --name trinect-f3-jump -p 127.0.0.1:2223:22 trinect-sshd
docker network connect trinect-f3 trinect-f3-jump
for n in 4 5 6; do docker run -d --name sv-multi-$n -p 127.0.0.1:222$n:22 trinect-sshd; done
docker stop sv-multi-6

TRINECT_SFTP_MB=128 cargo test -p trinect-ssh -- --ignored --test-threads=1
cargo test -p trinect -- --ignored three_machines_one_down probe_goes_through_the_jump
```

Sem `TRINECT_SFTP_MB`, o teste de queda do SFTP transfere 1 GB e precisa de 2 GB livres. Os dois testes do cofre (`cargo test -p trinect -- --ignored vault`) gravam e apagam uma entrada no Secret Service da sessão.

## Espaço em disco

O perfil `dev` compila as dependências sem informação de debug (`[profile.dev.package."*"]` no `Cargo.toml` da raiz). Os crates do workspace mantêm o debug completo. Medido no Windows em 20/12/2026, depois de `cargo build` e `cargo test --workspace --no-run`, o `target/` ocupa 7,1 GB, contra 9,8 GB com debug em tudo.

O fuzz é um workspace separado e tem o próprio `fuzz/target/`, que o `cargo clean` da raiz não apaga:

```bash
cargo clean
cargo clean --manifest-path fuzz/Cargo.toml
```

O teste de queda do SFTP sem `TRINECT_SFTP_MB` precisa de mais 2 GB livres (veja Testes contra OpenSSH).

## Commits

Commits em inglês, no formato [Conventional Commits](https://www.conventionalcommits.org/): `tipo(escopo): resumo`, com `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci` ou `chore`. Assunto no imperativo, em minúsculas, sem ponto final, com até 50 caracteres. O corpo explica o porquê quando ele não é óbvio e fecha a issue com `Closes #N`.

Comentários no código são em inglês e explicam o porquê. Texto que aparece na interface vai para os arquivos Fluent em `crates/trinect/locales/pt-BR` e `crates/trinect/locales/en`, nunca direto no código.

## Licença

Contribuições entram sob a mesma licença do projeto, MIT ou Apache-2.0, sem termos adicionais.
