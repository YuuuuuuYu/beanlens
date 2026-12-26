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
- **Debugger**: set breakpoints in the source and step through. The stack shows controller → service → repository and folds proxies and libraries. Looking at a variable never calls a method, so it never triggers lazy loading.
- **Run configurations**: reads Spring Boot, Application, Gradle, Maven, JUnit and Remote configurations from IntelliJ (`.idea`, `.run`) and Eclipse (`.launch`, workspace). Without any, it finds `@SpringBootApplication` and runs that.
- **Tidy**: brings only the lines an agent changed in line with your project's indentation and import order (`.editorconfig`, IntelliJ, Eclipse settings). If the build has Spotless or ktlint, it runs that.
- **Your own shortcuts**: import the keys you changed in IntelliJ or Eclipse from the settings menu.
- **API calls** (optional): pick an API, send a request drafted from the code, and read the response. Turn it on under Extras in the settings.
- **Agent runner**: set how many run at once and the rest wait. When a job ends, its processes are cleaned up, including detached daemons.
- **Three layouts**: source, commands, split.

## What it does not do yet

- Expression evaluation, conditional breakpoints and hot swap.
- Running external servers such as Tomcat. You can attach the debugger to one that is already running.
- Every rule of the IntelliJ/Eclipse formatters. Tidy fixes indentation and import order, and never splits or joins lines.
- Sending files in API calls.
- No completion or type checking. The editor is for reading and small edits.
- Renamed files show up as removed and added.
- WebFlux functional routes (`router { … }`) are not recognised as APIs.

The analysis is static, so it cannot see reflection, `getBean`, or SQL built at runtime. Uncertain links are marked with `?`.

## Install

Get the file for your system from [Releases](https://github.com/YuuuuuuYu/beanlens/releases). `git` must be installed. These are early, **unsigned** builds.

| System | File | Then |
|---|---|---|
| macOS (Apple silicon) | `…-macos-arm64.dmg` | drag beanlens to Applications |
| macOS (Intel) | `…-macos-x64.dmg` | drag beanlens to Applications |
| Windows | `…-windows-x64.zip` | unzip, run `beanlens-app.exe` |
| Linux | `…-linux-x64.tar.gz` | unpack, run `./beanlens-app` (needs a Vulkan driver) |

macOS blocks the first launch because the app is not notarized: open it once, then choose **Open Anyway** in System Settings → Privacy & Security. Windows may show a SmartScreen warning: **More info → Run anyway**.

The command line tool `beanlens` is in the zip and tar.gz; on macOS it is at `beanlens.app/Contents/MacOS/beanlens`.

### Build from source

Needs the latest stable [Rust](https://rustup.rs) and `git`.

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

### Running and debugging

![stopped at a breakpoint](docs/images/debug.png)

Pick a run configuration at the top and press **Run** or **Debug**. Click left of a line number to set a breakpoint. Choose IntelliJ or Eclipse shortcuts in the settings, or import your own.

| Action | IntelliJ | Eclipse |
|---|---|---|
| debug / run | shift-F9 / shift-F10 | F11 / ctrl-F11 |
| breakpoint | ctrl-F8 | ctrl-shift-b |
| continue | F9 | F8 |
| step over | F8 | F6 |
| step into / out | F7 / shift-F8 | F5 / F7 |
| tidy changed lines | ctrl-alt-L | ctrl-shift-F |

Your project's own Gradle or Maven does the running, and build files are not modified. Values of environment variables in a configuration are never shown.

### API calls

![waiting for a response while stopped at a breakpoint](docs/images/request.png)

Turn it on under settings → Extras, and **Call** appears above the source of an API. The path, query and body come from the code; the address comes from `application.yml` and the run configuration. Requests go through the `curl` on your computer, and nothing is sent until you press the button.

## Command line

```sh
beanlens review                      # changes since the last commit
beanlens review --base main          # changes since the branch left main
beanlens review --json               # for agents and CI
beanlens flow 'POST /orders'         # from an API down to tables
beanlens table orders                # APIs that reach this table
beanlens runs                        # run configurations and the commands they become
beanlens tidy                        # check changed lines against the project's style
beanlens tidy --write                # fix them
```

## License

[Apache-2.0](LICENSE). Spring is a trademark of Broadcom Inc. This project is not affiliated with Broadcom.
