<img src="packaging/icon/beanlens.svg" width="96" align="right" alt="">

# beanlens

[한국어](README.ko.md)

A lightweight tool for reviewing AI-written Spring code **by Spring unit, not by file**.

Instead of a list of changed files, it shows which API goes through which service and repository to which table, and which of those steps changed.

![beanlens window](docs/images/flow.png)

> Early version. What works and what does not is listed below.

## What it does

- **Change review**: compares with the last commit or a branch and shows changed APIs, transactions, queries, entities and config in their flow. Browse them by folder or by API. Every changed file is listed, even when it cannot be classified.
- **JPA and MyBatis in one flow**: Spring Data, `@Query`, QueryDSL, MyBatis XML, annotations and string statement ids, legacy iBATIS, and JdbcTemplate.
- **Things to check**: writes inside read-only transactions, `@Transactional` that has no effect on calls within the same class, `${}` substitution, updates and deletes without WHERE, and more.
- **Java and Kotlin**, Gradle and Maven, multi-module. Projects are read without building or running them.
- **Debugger**: set breakpoints in the source and step through. The stack shows controller → service → repository and folds proxies and libraries. Looking at a variable never calls a method, so it never triggers lazy loading.
- **Run configurations**: reads Spring Boot, Application, Gradle, Maven, JUnit and Remote configurations from IntelliJ (`.idea`, `.run`) and Eclipse (`.launch`, workspace). Without any, it finds `@SpringBootApplication` and runs that.
- **Tomcat**: runs and debugs WAR projects on an installed Tomcat, with the settings from IntelliJ, Smart Tomcat or an Eclipse server. It starts without packaging a war, and pages and classes can be updated while it runs. Spring Boot projects never see it.
- **Imports IDE settings**: if the project was used in IntelliJ or Eclipse, it lists the Java, run configurations, Gradle and Maven settings, encoding and shortcuts found there, and applies only what you pick.
- **Git**: history of commits, files, folders and methods, comparing commits and branches, the last commit of each line, committing selected files, push and pull, switching branches, stash.
- **Finds the right JDK**: looks up installed JDKs, including the ones registered in IntelliJ or Eclipse and ones unpacked onto a drive, and runs with the one that fits the project's Java and Gradle versions. No `JAVA_HOME` needed.
- **Says why a run failed**: picks the reason out of the output, and jumps to the line of a compile error.
- **Format**: a button appears only when lines an agent changed differ from your project's indentation or import order (`.editorconfig`, IntelliJ, Eclipse settings). It fixes just those lines. Spotless or ktlint from the build can be run too.
- **Saves by itself**: like IntelliJ, when you pause, switch file or window, or run. A file an agent changed in the meantime is never overwritten; you are asked.
- **Terminal shell**: finds the shells on the computer and lets you pick one. On Windows it follows the default profile of Windows Terminal.
- **Logs**: right-click the terminal to clear, find, save to a file or run again, and go from a stack trace line to its source. The application, the build tool and the console are told the same encoding, so non-English text stays readable.
- **Right-click menu**: compare changes, run a test, set a breakpoint, send a request, copy SQL, revert a file, or insert the location into a running agent.
- **Your own shortcuts**: import the keys you changed in IntelliJ or Eclipse from the settings menu.
- **API calls** (optional): pick an API, send a request drafted from the code, and read the response. Turn it on under Extras in the settings.
- **Runs commands and agents**: start `./gradlew test` or `claude` from the same box. Agents started inside a terminal are recognised too. When a job ends, its processes are cleaned up, including detached daemons. Set a memory budget to be asked before starting more once running jobs use that much.
- **Previews**: Markdown and SVG next to their source, and PNG, JPEG, GIF, WebP and other images with zoom. Anything else opens in its default app.
- **Movable panels**: put the list, runs and debug panels on any side. Shortcuts switch between source only, commands only and both.

## What it does not do yet

- Expression evaluation and conditional breakpoints.
- Hot swap for Spring Boot and main-class runs. Method bodies can be swapped in applications on Tomcat.
- Running servers other than Tomcat (Jetty, WildFly, WebLogic). You can attach the debugger to one that is already running.
- Every rule of the IntelliJ/Eclipse formatters. Tidy fixes indentation and import order, and never splits or joins lines.
- Sending files in API calls.
- No completion or type checking. The editor is for reading and small edits.
- In the Changes tab, renamed files show up as removed and added. History and commit comparisons show the rename.
- Resolving git conflicts in the UI. Use the terminal or an agent.
- WebFlux functional routes (`router { … }`) are not recognised as APIs.

The analysis is static, so it cannot see reflection, `getBean`, or SQL built at runtime. Uncertain links are marked with `?`.

## Install

`git` must be installed. Windows and Linux are supported.

### Windows

Download from [Releases](https://github.com/YuuuuuuYu/beanlens/releases).

Run this line in PowerShell. It installs for the current user, adds a Start menu entry and needs no administrator rights. The [script](install.ps1) compares the download with the SHA-256 list published in the release and stops if they differ.

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

To update, run it again; your settings stay. To remove it, use Settings → Apps. An earlier `.msi` install is replaced by it.

Or download `…-windows-x64.zip`, unzip it and run `beanlens-app.exe` without installing.

These are early, **unsigned** builds, so for the zip "Windows protected your PC" may appear the first time. Choose **More info → Run anyway**, or before unpacking, right-click the download, open Properties and tick **Unblock**. The one-line install does not get this warning, which comes from a mark that **browsers** put on downloads.

The command line tool `beanlens.exe` comes along. Once installed it is in `%LOCALAPPDATA%\Programs\beanlens`.

### Linux

64-bit x86 only, with **glibc 2.35 or newer**: Ubuntu 22.04, Debian 12, Fedora 36 or later. On RHEL 9 and its rebuilds (glibc 2.34) the command line tool runs but the desktop app does not.

The app needs xcb, xkbcommon, Wayland, EGL and a **Vulkan driver**. Most desktop installs have them. On Ubuntu and Debian:

```sh
sudo apt install git curl libxcb1 libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libwayland-egl1 libegl1 libvulkan1 mesa-vulkan-drivers
```

With the NVIDIA proprietary driver, Vulkan comes with that driver. Then install with the one line above:

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

| What | Where |
|---|---|
| the app | `~/.local/opt/beanlens` |
| the `beanlens` and `beanlens-app` commands | `~/.local/bin` |
| application menu entry | `~/.local/share/applications/beanlens.desktop` |
| your settings | `~/.config/beanlens` |

If the `beanlens` command is not found, add `export PATH="$HOME/.local/bin:$PATH"` to `~/.profile` and log in again. If the window does not open, run `beanlens-app` in a terminal to see the message.

To remove it (delete `~/.config/beanlens` too if you do not want to keep your settings):

```sh
rm -rf ~/.local/opt/beanlens
rm -f ~/.local/bin/beanlens ~/.local/bin/beanlens-app
rm -f ~/.local/share/applications/beanlens.desktop ~/.local/share/icons/hicolor/256x256/apps/beanlens.png
```

The window has been checked on Ubuntu under a virtual X11 display with software rendering, not yet on a real GPU or under Wayland.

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

| Key | Action |
|---|---|
| ctrl-1 / 2 / 3 | source / commands / split |
| ctrl-k | find |
| ctrl-d | switch between code and compare |
| ctrl-s | save now; it normally saves by itself, which you can turn off in the settings |
| ctrl-shift-t | new terminal |
| ctrl-r | read again |

### The list

![right-click menu](docs/images/menu.png)

Icons on the left say what something is (controller, service, repository, query). Labels on the right say how it changed (added, changed, removed, affected). Settings (the gear) → **Icons** names each icon.

![changes by folder](docs/images/split.png)

The Changes tab groups by **Folders** or by **APIs**. By folder, each file lists its changed methods and queries, with the API that reaches them after the arrow. By API, the flow from controller to table shows where the changes are.

![files tab](docs/images/files.png)

Folders alternate between yellow and blue by depth, and a line in the same color runs to the end of each folder. Build output (`build`, `target`, `node_modules` and so on) and hidden folders such as `.git` are left out.

### Documents and images

![Markdown preview](docs/images/preview.png)

Markdown and SVG files open as a preview. Switch between **Code**, **Code and preview** and **Preview** at the top right; the choice is remembered. The preview follows as you type.

- Links to project files open here, web addresses open in your browser. `#heading` and `Order.java#L20` work too.
- Only images inside the project are shown in documents. Images on the web are never downloaded.
- Zoom an image with ctrl and the mouse wheel, or with the buttons at the top right. GIFs with a very large number of frames show only the first one, to save memory.

### Moving panels

![moving a panel](docs/images/panels.png)

Drag the six dots (⠿) at the head of the list, runs or debug panel, and the place it will land is painted. Drop at the edge of the window to take that whole side, or over another panel to sit beside, above or below it. Clicking the dots opens a menu with the same choices. Places and sizes are kept, and Settings → **Panel layout** brings back the default.

### Opening a project for the first time: importing IDE settings

![the import window](docs/images/import.png)

If the project has `.idea`, `.classpath` or `.settings`, or an Eclipse workspace that imported it is found, you are asked once. To do it again, pick **Import IDE settings** under Settings (the gear). The IDE's own files are only read.

| What | IntelliJ | Eclipse |
|---|---|---|
| Java | project JDK, Gradle JVM | JRE in `.classpath`, JREs registered in the workspace |
| Run configurations | `.idea`, `.run` | `.launch`, workspace |
| Gradle | installation, user home, offline, VM options | Buildship settings |
| Maven | `settings.xml`, repository, profiles, offline | m2e settings |
| Encoding | project or source folder encoding | same |
| Shortcuts | including keys you changed | same |

Sources saved as EUC-KR (MS949) are read as they are, and saved back in the same encoding.

### History and comparing

![history](docs/images/history.png)

Click a commit in the **History** tab to see what it changed. Click the branch name at the top to commit, push, pull or switch branches.

| To see | Do |
|---|---|
| history of a file, folder or method | right-click it in the list |
| a branch or commit against the current code | the branch menu, or right-click the commit |
| two commits against each other | right-click one and **Pick for comparison**, then right-click the other |
| who changed this line, and why | put the cursor on it and look below the source |
| before and after next to each other | **Side by side** in the comparison |

Commit, push and pull run in the terminal as they are, so you see the output of hooks and login prompts. There is no button to force-push or to delete commits.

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
| format changed lines | ctrl-alt-L | ctrl-shift-F |

Drag over the terminal to copy. Wrapped lines are joined again. With something selected Ctrl+C copies too; with nothing selected it goes to the program.

![Right-click menu of the terminal](docs/images/terminal.png)

| Right-click in the terminal | Key | What it does |
|---|---|---|
| `Go to OrderService.java:6` | | opens the source a stack trace or compile error line points to |
| Find | ctrl-shift-F | starts from the latest match. Enter goes up, shift-Enter goes down |
| Clear | ctrl-shift-K | clears all output, scrolled-off lines included. The program keeps running |
| Save to file | | writes the output so far as UTF-8 |
| Insert into the agent | | pastes the selected log into the running agent |
| Run again | | stops it if it is up, waits until it has ended, and starts it |

#### Output encoding

The default is **Automatic**: `-Dfile.encoding` in the VM options, then the project encoding imported from the IDE, then UTF-8. The application, Gradle, Maven, Tomcat and the Windows console are all told the same one. If your logging configuration names another encoding, pick it in the terminal's right-click menu or in the settings. The choice is kept per project and applies to a running application once it is run again.

The choices are UTF-8, EUC-KR (CP949), Windows-1252 (ISO-8859-1), Windows-1251, Shift_JIS, GBK and Big5. Terminals and agents you open yourself keep the system's setting until you pick one.

The working folder is the one in the run configuration. If it does not exist, the module folder is used and the first lines of the terminal say so.

#### Terminal shell

New terminals and the commands typed in the box run in the shell chosen here. Change it under settings → **Terminal shell**; a program that is not listed can be picked as a file.

- **Windows**: looks for PowerShell, Windows PowerShell, Command Prompt, Git Bash and WSL. Unless you pick one, the default profile of Windows Terminal is used, or PowerShell without it. Up to 0.8.0 it was Command Prompt, so pick that one if your commands use cmd syntax such as `&`.
- **Linux**: looks in `SHELL` and `/etc/shells`, and uses `SHELL` unless you pick one.

#### Running on Tomcat

If a Gradle or Maven module is packaged as a war and is not Spring Boot, a **Tomcat settings** button appears next to the run configuration.

| Section | What can be changed |
|---|---|
| Server | Tomcat folder, JDK, HTTP port, JMX port, VM options, environment variables |
| Deployment | context path, exploded (war exploded) or war file |
| Before launch | whether to build, and Gradle tasks or Maven goals to run before that |
| After launch | whether to open a browser, and at which address |
| While running | what **Update** does, and what happens when you leave the window |

- If your IDE has a Tomcat configuration, its values are the starting point and only your changes are kept here. The IDE's files are not touched.
- Tomcat is looked up in your IDE's servers, `CATALINA_HOME` and the usual folders. Projects on `javax` get 9 or earlier, `jakarta` gets 10 or later.
- The installation is not modified. A copy of its `conf` gets the port and the application. The application's `META-INF/context.xml` and Tomcat's `setenv` are applied.
- An exploded deployment neither builds a war nor copies files: the compiled folders and jars are mounted into Tomcat as they are. With settings that only `war` applies (overlays, filtering and the like), or on Tomcat 7, the war is built first and the terminal says why.
- JMX accepts connections from this computer only.
- Environment variables are edited in a table opened with **Edit**. **Paste** takes `.env` lines or a single `NAME=value;NAME=value` line and replaces the value of a name that is already there. Variables from your IDE are marked `IDE` and their values are hidden: type a value to override one, or leave it empty to keep the IDE's. After **OK** in the table, save the settings to keep the change.
- Eclipse projects without a build file cannot be deployed yet.

While the server is up, the **Update** button (ctrl-F10 in the IntelliJ style) applies what you changed. The arrow next to it offers each way.

| Choice | What happens |
|---|---|
| Update resources | rebuilds the resources. Files in the `webapp` folder of an exploded deployment show up as soon as they are saved |
| Update classes and resources | compiles, and **when started with debug** swaps the changed classes in. Added or removed methods and fields cannot be swapped, and it suggests a redeploy |
| Redeploy | rebuilds and deploys the application again, leaving Tomcat up |
| Restart server | stops and starts it. This is the default |

The JDK is chosen in this order: the one your IDE uses for the project, the version in the build file, `JAVA_HOME`. The bottom line shows the version. Hover over it for the reason and location, and click it to change.

Your project's own Gradle or Maven does the running, and build files are not modified. Values of environment variables in a configuration are never shown.

### API calls

![a request drafted from the code](docs/images/request.png)

Right-click an API and choose **Send a request**, or turn it on under settings → Extras to get **Send request** above the source. The path, query and body come from the code; the address comes from `application.yml` and the run configuration. Requests go through the `curl` on your computer, and nothing is sent until you press the button.

## Command line

```sh
beanlens review                      # changes since the last commit
beanlens review --base main          # changes since the branch left main
beanlens review --json               # for agents and CI
beanlens flow 'POST /orders'         # from an API down to tables
beanlens table orders                # APIs that reach this table
beanlens runs                        # run configurations and the commands they become
beanlens java                        # the Java in use and why, JDKs found, IDE settings that can be imported
beanlens tidy                        # check changed lines against the project's style
beanlens tidy --write                # fix them
```

## License

[Apache-2.0](LICENSE). Spring is a trademark of Broadcom Inc. This project is not affiliated with Broadcom.
