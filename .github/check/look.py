import os, subprocess, time, json, shutil, urllib.request, zipfile, io, ctypes, glob, socket
out = os.path.abspath("out"); os.makedirs(out, exist_ok=True)
log = open(os.path.join(out, "log.txt"), "w", encoding="utf-8")
def say(*a):
    s = " ".join(str(x) for x in a); print(s.encode("ascii", "replace").decode(), flush=True); log.write(s + "\n"); log.flush()
def sh(c, **k):
    r = subprocess.run(c, shell=True, capture_output=True, **k); return (r.stdout + r.stderr).decode("utf-8", "replace")
def ps(c): return sh(["powershell", "-NoProfile", "-Command", c] if False else 'powershell -NoProfile -Command "' + c.replace('"', '\\"') + '"')
def shot(n):
    ps("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object System.Drawing.Bitmap $b.Width,$b.Height; $g=[System.Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size); $i.Save('" + os.path.join(out, n + ".png") + "')")
def keys(pid, k):
    say("keys", k, ps("Add-Type -AssemblyName System.Windows.Forms,Microsoft.VisualBasic; [Microsoft.VisualBasic.Interaction]::AppActivate(%d); Start-Sleep -m 400; [System.Windows.Forms.SendKeys]::SendWait('%s')" % (pid, k)).strip())
def port_open(p):
    try: socket.create_connection(("127.0.0.1", p), 1).close(); return True
    except OSError: return False
def procs(): return sh('powershell -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object {$_.Name -match \'java|cmd|conhost|gradle|beanlens\'} | Select-Object ProcessId,ParentProcessId,CommandLine | ConvertTo-Json -Compress"')[:6000]

say(ps("(Get-CimInstance Win32_OperatingSystem).Caption"), "JAVA_HOME", os.environ.get("JAVA_HOME"), shutil.which("java"), shutil.which("gradle"), shutil.which("mvn"))
subprocess.run("gh run download " + open(".github/check/run.txt").read().strip() + " -n windows-x64 -D dl -R " + os.environ["GITHUB_REPOSITORY"], shell=True, check=True)
zipfile.ZipFile(glob.glob("dl/*.zip")[0]).extractall("app")
app = os.path.abspath(glob.glob("app/*/beanlens-app.exe")[0])
def starter(kind, dst):
    u = "https://start.spring.io/starter.zip?type=%s&language=java&dependencies=web&javaVersion=17&name=demo&artifactId=demo" % kind
    z = urllib.request.urlopen(urllib.request.Request(u, headers={"User-Agent": "beanlens-check"})).read()
    os.makedirs(dst, exist_ok=True); zipfile.ZipFile(io.BytesIO(z)).extractall(dst)
    p = next(f for f in glob.glob(dst + "/src/main/java/**/*.java", recursive=True))
    open(os.path.join(os.path.dirname(p), "Hi.java"), "w").write("package com.example.demo;\nimport org.springframework.web.bind.annotation.*;\n@RestController\nclass Hi {\n    @GetMapping(\"/hi\")\n    String hi() {\n        String a = \"x\";\n        return a;\n    }\n}\n")
    say("boot", [l.strip() for l in open(glob.glob(dst + "/build.gradle")[0] if kind.startswith("gradle") else dst + "/pom.xml") if "boot" in l][:4])

user32 = ctypes.windll.user32; user32.SetProcessDPIAware()
def click(x, y, right=False):
    user32.SetCursorPos(x, y); time.sleep(.4); d, u = (8, 16) if right else (2, 4)
    user32.mouse_event(d, 0, 0, 0, 0); time.sleep(.08); user32.mouse_event(u, 0, 0, 0, 0); time.sleep(.6)
def opened(name, project, env):
    sh("taskkill /F /IM java.exe"); say("=====", name)
    p = subprocess.Popen([app, project], env=env); time.sleep(12)
    ps("Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.Interaction]::AppActivate(%d)" % p.pid); time.sleep(1); return p
def wait8080(t0, limit):
    while time.time() - t0 < limit:
        if port_open(8080): return True
        time.sleep(1)
    return False
def close(p): p.kill(); sh("taskkill /F /IM java.exe"); time.sleep(2)

def tap(p, name, right=False):
    say(sh('powershell -NoProfile -ExecutionPolicy Bypass -File .github\\check\\click.ps1 -Id %d -Name "%s"%s' % (p.pid, name, " -Right" if right else "")).strip()); time.sleep(.8)
base = dict(os.environ); base["BEANLENS_LANG"] = "ko"
D = r"C:\work\demo"; starter("gradle-project", D)
sh('cd /d %s && git init -q && git add -A && git -c user.name=t -c user.email=t@t commit -qm init' % D)
H = D + r"\src\main\java\com\example\demo\Hi.java"
open(H, "a").write("// \n")
def ran(name, limit=120):
    t = time.time(); say(name, "8080:", wait8080(t, limit), int(time.time() - t), "s")
# 1. 마우스로 실행 -> 멈추기 -> 배치 바꾸기
p = opened("mouse-run", D, base); shot("a1-open"); tap(p, "실행"); ran("mouse run"); time.sleep(2); shot("a2-running")
tap(p, "멈추기"); time.sleep(9); say("stopped:", not port_open(8080)); shot("a3-stopped"); tap(p, "소스"); time.sleep(1); shot("a4-source"); close(p)
# 2. 마우스로 디버그: 우클릭으로 중단점, 요청, 멈춤
json.dump({"layout": "split"}, open(os.environ["APPDATA"] + r"\beanlens\settings.json", "w"))
p = opened("mouse-debug", D, base); tap(p, "구조"); time.sleep(1); click(90, 172, True); time.sleep(1); shot("b1-menu"); tap(p, "첫 줄에 중단점*"); shot("b2-break"); tap(p, "디버그"); ran("mouse debug"); time.sleep(3)
q = subprocess.Popen('curl -s -m 60 http://127.0.0.1:8080/hi', shell=True, stdout=subprocess.PIPE); time.sleep(5); shot("b3-stopped"); say("waiting at breakpoint:", q.poll() is None)
tap(p, "계속"); time.sleep(3); say("answer:", q.poll(), q.stdout.read() if q.poll() is not None else None); shot("b4-after"); close(p)
# 3. 자바가 등록되지 않은 컴퓨터
jdk = os.environ["JAVA_HOME"]; home = os.environ["USERPROFILE"]; os.makedirs(home + r"\.jdks", exist_ok=True)
sh('mklink /J "%s\\.jdks\\temurin-17.0.21" "%s"' % (home, jdk))
def clean(v): return ";".join(x for x in v.split(";") if not any(w in x.lower() for w in ("java", "jdk", "gradle", "maven", "chocolatey", "temurin")))
import winreg
for root, key in ((winreg.HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"), (winreg.HKEY_CURRENT_USER, "Environment")):
    try: k = winreg.OpenKey(root, key, 0, winreg.KEY_ALL_ACCESS)
    except OSError as e: say("reg", e); continue
    names = []; i = 0
    while True:
        try: names.append(winreg.EnumValue(k, i)); i += 1
        except OSError: break
    for n, v, t in names:
        if "JAVA" in n.upper(): winreg.DeleteValue(k, n)
        elif n.upper() == "PATH": winreg.SetValueEx(k, n, 0, t, clean(v))
nojava = {k: v for k, v in base.items() if "JAVA" not in k.upper()}
for k in list(nojava):
    if k.upper() == "PATH": nojava[k] = clean(nojava[k])
p = opened("intellij-jdk-only", D, nojava); tap(p, "실행"); ran("no java", 90); shot("c1-nojdk"); close(p)
bad = dict(nojava); bad["JAVA_HOME"] = r"C:\Program Files\Java\jdk-11.0.2"
p = opened("bad-java-home", D, bad); tap(p, "실행"); ran("bad JAVA_HOME", 90); shot("c2-badhome"); close(p)
old = dict(nojava); old["JAVA_HOME"] = os.environ.get("JAVA_HOME_8_X64", "")
p = opened("jdk8", D, old); tap(p, "실행"); ran("JDK 8 only in JAVA_HOME", 90); shot("c3-jdk8"); close(p)
# 4. 빈칸이 든 폴더와 컴파일 오류
S = r"C:\work\my shop\demo app"; shutil.copytree(D, S, ignore=shutil.ignore_patterns("build", ".gradle", ".git"))
p = opened("space", S, base); tap(p, "실행"); ran("space", 90); close(p)
open(S + r"\src\main\java\com\example\demo\Hi.java", "a").write("class Broken { int x = y; }\n")
p = opened("broken", S, base); tap(p, "실행"); time.sleep(25); shot("d1-broken"); tap(p, "오류 난 줄 보기"); time.sleep(1); shot("d2-line"); close(p)
os.makedirs(D + r"\.idea", exist_ok=True)
open(D + r"\.idea\workspace.xml", "w").write('<project version="4"><component name="RunManager" selected="Tomcat Server.Tomcat 9"><configuration name="Tomcat 9" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" factoryName="Local"><option name="x" value="1"/></configuration></component></project>')
p = opened("tomcat", D, base); tap(p, "실행"); ran("tomcat selected", 90); close(p)
