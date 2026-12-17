#!/usr/bin/env python3
"""Rough timings and memory of the real wviewer binary.

    python3 scripts/bench.py corpus DIR          # make test files in DIR
    python3 scripts/bench.py tui BIN DIR         # time the TUI on each file (needs tmux)
    python3 scripts/bench.py gui BIN DIR         # time the GUI window (needs Xvfb running, DISPLAY, xdotool)

`corpus` needs openpyxl, python-docx, python-pptx and reportlab
(`pip install openpyxl python-docx python-pptx reportlab`).

`tui` starts `BIN FILE` in a detached tmux pane (160x48) for each file and
watches the screen every 2 ms:
  - first screen: the first line of the file is on the screen
  - fully loaded: the status line shows the line count ("N lines") and no "Loading"
  - memory: VmRSS of the process at each point and its peak (VmHWM)
  - scroll: time from a PageDown key to the changed screen (median of 20)
  - switch: in a directory listing, time from `j` (next file) to its preview
Times include starting tmux and reading its screen (about 15 ms: `less` on a
small file measures the same), so they are an upper bound. TMUX is removed
from the environment: otherwise the image-protocol query is passed through to
an outer terminal, which a detached session lacks, and startup waits 2 s for
the answer (an attached tmux answers at once). Run it twice: the first run mostly measures the disk
cache. HOME points to an empty temp dir so your config and resume positions
are not used.
"""
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

MARK = "BENCH-FIRST-LINE"


def corpus(d):
    os.makedirs(d, exist_ok=True)
    line = "あいうえお かきくけこ The quick brown fox jumps over the lazy dog 0123456789\n"

    def text(name, size):
        p = os.path.join(d, name)
        with open(p, "w", encoding="utf-8") as f:
            f.write(MARK + "\n")
            n = 0
            i = 0
            while n < size:
                s = f"{i:08d} {line}"
                f.write(s)
                n += len(s.encode())
                i += 1

    text("small.txt", 4 * 1024)
    text("large-128mb.txt", 128 * 1024 * 1024)

    # source code (syntax colouring): a small file and one just under the 2 MiB limit
    def code(name, size):
        with open(os.path.join(d, name), "w", encoding="utf-8") as f:
            f.write(f"// {MARK}\n")
            n, i = 0, 0
            while n < size:
                s = (f"/// 関数 {i} の説明\n"
                     f"pub fn item_{i}(x: &str) -> Option<u32> {{\n"
                     f"    let s = \"文字列 {i}\"; /* コメント */\n"
                     f"    if x.len() > {i % 97} {{ return Some({i}); }}\n"
                     f"    None\n}}\n\n")
                f.write(s)
                n += len(s.encode())
                i += 1

    code("small.rs", 4 * 1024)
    code("code-1.9mb.rs", 1900 * 1024)

    with open(os.path.join(d, "large-40mb.csv"), "w", encoding="utf-8") as f:
        f.write(f"{MARK},品名,数量,単価,備考\n")
        i, n = 0, 0
        while n < 40 * 1024 * 1024:
            s = f"{i},りんご{i % 97},{i % 13},{i % 1000}.5,テスト行 {i}\n"
            f.write(s)
            n += len(s.encode())
            i += 1

    with open(os.path.join(d, "doc.md"), "w", encoding="utf-8") as f:
        f.write(f"# {MARK}\n\n")
        for i in range(2000):
            f.write(f"## 見出し {i}\n\n本文の段落 {i}。**太字** と `code` と [リンク](#x)。\n\n- 項目 a\n- 項目 b\n\n")

    import openpyxl

    wb = openpyxl.Workbook(write_only=True)
    ws = wb.create_sheet("データ")
    ws.append([MARK, "品名", "数量", "単価"])
    for i in range(200_000):
        ws.append([i, f"りんご{i % 97}", i % 13, i * 0.5])
    wb.save(os.path.join(d, "rows-200k.xlsx"))

    import docx

    doc = docx.Document()
    doc.add_paragraph(MARK)
    for i in range(3000):
        doc.add_paragraph(f"段落 {i}: {line.strip()}")
    doc.save(os.path.join(d, "doc-3000para.docx"))

    import pptx

    prs = pptx.Presentation()
    for i in range(200):
        s = prs.slides.add_slide(prs.slide_layouts[1])
        s.shapes.title.text = MARK if i == 0 else f"スライド {i}"
        s.placeholders[1].text = f"本文 {i}\n{line.strip()}"
    prs.save(os.path.join(d, "slides-200.pptx"))

    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.cidfonts import UnicodeCIDFont
    from reportlab.pdfgen import canvas

    pdfmetrics.registerFont(UnicodeCIDFont("HeiseiMin-W3"))
    c = canvas.Canvas(os.path.join(d, "pages-500.pdf"))
    for p in range(500):
        c.setFont("Helvetica", 11)
        y = 800
        if p == 0:
            c.drawString(72, y, MARK)
            y -= 16
        c.setFont("HeiseiMin-W3", 11)
        for i in range(45):
            c.drawString(72, y, f"{p + 1} ページ {i} 行目 日本語のテキスト Hello PDF")
            y -= 16
        c.showPage()
    c.save()
    print(f"corpus written to {d}")


def tmux(*args):
    return subprocess.run(["tmux", "-L", "wvbench", *args], capture_output=True, text=True).stdout


def screen():
    return tmux("capture-pane", "-p", "-t", "b")


def mem(pid):
    out = {}
    try:
        with open(f"/proc/{pid}/status") as f:
            for l in f:
                k, _, v = l.partition(":")
                if k in ("VmRSS", "VmHWM"):
                    out[k] = int(v.split()[0]) / 1024
    except OSError:
        pass
    return out


def wait(cond, timeout=120.0):
    t0 = time.perf_counter()
    while time.perf_counter() - t0 < timeout:
        s = screen()
        if cond(s):
            return time.perf_counter(), s
        time.sleep(0.002)
    return None, screen()


def start(cmd, env_home):
    tmux("kill-server")
    time.sleep(0.3)
    t0 = time.perf_counter()
    tmux("new-session", "-d", "-s", "b", "-x", "160", "-y", "48",
         f"exec env -u TMUX -u TERM_PROGRAM LC_ALL=C.UTF-8 HOME={env_home} XDG_CONFIG_HOME={env_home} TERM=xterm-256color {cmd}")
    pid = int(tmux("display", "-p", "-t", "b", "#{pane_pid}").strip())
    return t0, pid


def loaded(s):
    last = [l for l in s.splitlines() if l.strip()]
    status = "\n".join(last[-2:])
    return re.search(r"\d+ lines", status) and "Loading" not in s


def changed_after(key, timeout=10.0):
    before = screen()
    t0 = time.perf_counter()
    tmux("send-keys", "-t", "b", key)
    t1, _ = wait(lambda s: s != before, timeout)
    return (t1 - t0) * 1000 if t1 else None


def fmt_ms(x):
    return "-" if x is None else (f"{x:.0f}ms" if x >= 10 else f"{x:.1f}ms")


def tui(bin_, d):
    home = tempfile.mkdtemp(prefix="wvbench-home-")
    files = sorted(f for f in os.listdir(d) if os.path.isfile(os.path.join(d, f)))
    print(f"{'file':<22}{'size':>9}{'first':>9}{'RSS':>8}{'loaded':>9}{'RSS':>8}{'peak':>8}{'scroll':>9}")
    for name in files:
        p = os.path.join(d, name)
        t0, pid = start(f"{bin_} '{p}'", home)
        t1, _ = wait(lambda s: MARK in s)
        m1 = mem(pid)
        t2, _ = wait(loaded)
        m2 = mem(pid)
        scrolls = [changed_after("PageDown") for _ in range(20)] if t2 else []
        scrolls = [s for s in scrolls if s is not None]
        tmux("kill-server")
        size = os.path.getsize(p)
        print(f"{name:<22}{size / 1048576:>8.1f}M"
              f"{fmt_ms((t1 - t0) * 1000 if t1 else None):>9}{m1.get('VmRSS', 0):>7.0f}M"
              f"{fmt_ms((t2 - t0) * 1000 if t2 else None):>9}{m2.get('VmRSS', 0):>7.0f}M"
              f"{m2.get('VmHWM', 0):>7.0f}M"
              f"{fmt_ms(statistics.median(scrolls) if scrolls else None):>9}")

    # moving the cursor through the directory listing: from `j` until the
    # preview's title shows the next file and its first line is drawn, and
    # until it is fully loaded
    t0, pid = start(f"{bin_} '{d}'", home)
    wait(lambda s: files[0] in s)
    time.sleep(1.0)
    print(f"\n{'next file (j)':<22}{'shown':>9}{'loaded':>9}")
    for name in files:
        title = re.compile(r"┌" + re.escape(name) + "─")
        t = time.perf_counter()
        tmux("send-keys", "-t", "b", "j")
        t1, _ = wait(lambda s: title.search(s) and MARK in s, 30)
        t2, _ = wait(lambda s: "Loading" not in s, 30)
        print(f"{name:<22}{fmt_ms((t1 - t) * 1000 if t1 else None):>9}"
              f"{fmt_ms((t2 - t) * 1000 if t2 else None):>9}")
        time.sleep(0.5)
    m = mem(pid)
    tmux("kill-server")
    print(f"after visiting all files: RSS {m.get('VmRSS', 0):.0f}M, peak {m.get('VmHWM', 0):.0f}M")
    shutil.rmtree(home, ignore_errors=True)


def gui(bin_, d):
    home = tempfile.mkdtemp(prefix="wvbench-home-")
    env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home)
    targets = [d] + [os.path.join(d, f) for f in ("small.txt", "pages-500.pdf")]
    for p in targets:
        t0 = time.perf_counter()
        proc = subprocess.Popen([bin_, "--gui", p], env=env,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        t1 = None
        while time.perf_counter() - t0 < 30:
            r = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(proc.pid)],
                               capture_output=True, text=True)
            if r.stdout.strip():
                t1 = time.perf_counter()
                break
            time.sleep(0.005)
        time.sleep(3)
        m = mem(proc.pid)
        proc.terminate()
        proc.wait()
        print(f"--gui {os.path.basename(p) or p:<20} window {fmt_ms((t1 - t0) * 1000 if t1 else None):>8}"
              f"  RSS after 3s {m.get('VmRSS', 0):.0f}M  peak {m.get('VmHWM', 0):.0f}M")
    shutil.rmtree(home, ignore_errors=True)


def main():
    a = sys.argv[1:]
    if len(a) == 2 and a[0] == "corpus":
        corpus(a[1])
    elif len(a) == 3 and a[0] == "tui":
        tui(os.path.abspath(a[1]), os.path.abspath(a[2]))
    elif len(a) == 3 and a[0] == "gui":
        gui(os.path.abspath(a[1]), os.path.abspath(a[2]))
    else:
        print(__doc__)
        sys.exit(2)


if __name__ == "__main__":
    main()
