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
subprocess.run("gh release download v0.2.0 -p *windows* -D dl -R " + os.environ["GITHUB_REPOSITORY"], shell=True, check=True)
zipfile.ZipFile(glob.glob("dl/*.zip")[0]).extractall("app")
app = os.path.abspath(glob.glob("app/*/beanlens-app.exe")[0])
def starter(kind, dst):
    u = "https://start.spring.io/starter.zip?type=%s&language=java&dependencies=web&javaVersion=17&name=demo&artifactId=demo" % kind
    z = urllib.request.urlopen(urllib.request.Request(u, headers={"User-Agent": "beanlens-check"})).read()
    os.makedirs(dst, exist_ok=True); zipfile.ZipFile(io.BytesIO(z)).extractall(dst)
    p = next(f for f in glob.glob(dst + "/src/main/java/**/*.java", recursive=True))
    open(os.path.join(os.path.dirname(p), "Hi.java"), "w").write("package com.example.demo;\nimport org.springframework.web.bind.annotation.*;\n@RestController\nclass Hi {\n    @GetMapping(\"/hi\")\n    String hi() {\n        String a = \"x\";\n        return a;\n    }\n}\n")
    say("boot", [l.strip() for l in open(glob.glob(dst + "/build.gradle")[0] if kind.startswith("gradle") else dst + "/pom.xml") if "boot" in l][:4])
def trial(name, project, env, key, wait=150):
    sh("taskkill /F /IM java.exe"); say("=====", name)
    p = subprocess.Popen([app, project], env=env); time.sleep(12); shot(name + "-1-open")
    keys(p.pid, key); time.sleep(6); shot(name + "-2-after")
    t = time.time(); ok = False
    while time.time() - t < wait:
        if port_open(8080): ok = True; break
        time.sleep(2)
    say(name, "port 8080 open:", ok, "after", int(time.time() - t)); time.sleep(3); shot(name + "-3-late"); say(procs())
    p.kill(); sh("taskkill /F /IM java.exe"); time.sleep(2)
base = dict(os.environ); base["BEANLENS_LANG"] = "ko"
nojava = {k: v for k, v in base.items() if k.upper() != "JAVA_HOME"}
nojava["PATH"] = ";".join(x for x in base["PATH"].split(";") if not any(w in x.lower() for w in ("java", "jdk", "javapath", "gradle", "maven", "chocolatey", "temurin")))
say("nojava java ->", shutil.which("java", path=nojava["PATH"]), shutil.which("git", path=nojava["PATH"]))
starter("gradle-project", r"C:\work\demo"); starter("maven-project", r"C:\work\mdemo"); starter("gradle-project", "C:\\work\\내 가게\\demo app")
trial("gradle", r"C:\work\demo", base, "+{F10}")
trial("gradle-debug", r"C:\work\demo", base, "+{F9}")
trial("gradle-space", "C:\\work\\내 가게\\demo app", base, "+{F10}")
trial("gradle-nojava", r"C:\work\demo", nojava, "+{F10}", 40)
trial("maven", r"C:\work\mdemo", base, "+{F10}", 240)
shutil.rmtree(r"C:\work\nw", ignore_errors=True); shutil.copytree(r"C:\work\demo", r"C:\work\nw"); [os.remove(os.path.join(r"C:\work\nw", f)) for f in ("gradlew", "gradlew.bat")]
trial("gradle-nowrapper", r"C:\work\nw", base, "+{F10}", 90)
