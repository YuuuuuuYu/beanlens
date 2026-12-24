# beanlens

[한국어](README.ko.md)

A lightweight tool for reviewing AI-written Spring code **by Spring unit, not by file**.

Instead of a list of changed files, it shows which API goes through which service and repository to which table, and which of those steps changed.

![beanlens window](docs/images/split.png)

> Early version. What works and what does not is listed below.

## What it does

- **Change review**: compares with the last commit or a branch and shows changed APIs, transactions, queries, entities and config in their flow. Every changed file is listed, even when it cannot be classified.
- **JPA and MyBatis in one flow**: Spring Data, `@Query`, QueryDSL, MyBatis XML, annotations and string statement ids, legacy iBATIS, and JdbcTemplate.
- **Things to check**: writes inside read-only transactions, `@Transactional` that has no effect on calls within the same class, `${}` substitution, updates and deletes without WHERE, and more.
- **Java and Kotlin**, Gradle and Maven, multi-module. Projects are read without building or running them.
- **Agent runner**: set how many run at once and the rest wait. When a job ends, its processes are cleaned up, including detached daemons.
- **Three layouts**: source, commands, split.

## What it does not do yet

- Debugging and importing IntelliJ/Eclipse settings come next. See the [requirements](docs/requirements.md) (Korean).
- No completion or type checking. The editor is for reading and small edits.
- Renamed files show up as removed and added.
- WebFlux functional routes (`router { … }`) are not recognised as APIs.

The analysis is static, so it cannot see reflection, `getBean`, or SQL built at runtime. Uncertain links are marked with `?`.

## Install

There are no release binaries yet. Building needs the latest stable [Rust](https://rustup.rs) and `git`.

```sh
git clone https://github.com/YuuuuuuYu/beanlens
cd beanlens
cargo build --release -p beanlens-cli   # command line: target/release/beanlens
cargo build --release -p beanlens-app   # desktop app: target/release/beanlens-app
```

On Linux the desktop app also needs:

```sh
sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libfontconfig-dev
```

## Desktop app

```sh
beanlens-app ~/work/my-spring-project
```

| Key (cmd on macOS) | Action |
|---|---|
| ctrl-1 / 2 / 3 | source / commands / split |
| ctrl-k | find |
| ctrl-d | show diff |
| ctrl-s | save; never overwrites a file that changed elsewhere in the meantime |
| ctrl-shift-t | new terminal |
| ctrl-r | read again |

## Command line

```sh
beanlens review                      # changes since the last commit
beanlens review --base main          # changes since the branch left main
beanlens review --json               # for agents and CI
beanlens flow 'POST /orders'         # from an API down to tables
beanlens table orders                # APIs that reach this table
```

## License

[Apache-2.0](LICENSE). Spring is a trademark of Broadcom Inc. This project is not affiliated with Broadcom.
