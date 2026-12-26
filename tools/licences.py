"""Collects the licences of every library in the apps into assets/licences.

Run it from the project folder when a library was added or updated:

    cd android && ./gradlew -q :app:dependencies --configuration releaseRuntimeClasspath > deps.txt
    python tools/licences.py android/deps.txt

It reads what Cargo and Gradle have already downloaded, and stops if a library has no known licence.
"""

import collections, glob, json, os, re, subprocess, sys, zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
LICENCE = re.compile(r"(licen[cs]e|copying|notice|copyright|unlicense)", re.I)
GRADLE = os.path.expanduser("~/.gradle/caches/modules-2/files-2.1")
APACHE_GROUPS = ("androidx.", "com.google.guava", "com.google.android.datatransport", "com.google.firebase",
                 "com.google.dagger", "com.google.errorprone", "javax.inject", "org.jetbrains", "org.jspecify")


def standard(name):
    return open(f"{HERE}/licences/{name}.txt", encoding="utf8").read()


def tidy(text):
    lines = [line.rstrip() for line in text.lstrip("\ufeff").replace("\r\n", "\n").replace("\f", "\n").split("\n")]
    return re.sub(r"\n{3,}", "\n\n", "\n".join(lines)).strip("\n")


def read(path):
    raw = open(path, "rb").read()
    try:
        return raw.decode("utf8")
    except UnicodeDecodeError:
        return raw.decode("latin-1")


class Book:
    def __init__(self):
        self.texts, self.index, self.libraries = [], {}, []

    def add(self, name, version, licence, url, texts):
        assert texts, f"no licence text for {name}"
        at = []
        for text in map(tidy, texts):
            if text and text not in self.index:
                self.index[text] = len(self.texts)
                self.texts.append(text)
            if text and self.index[text] not in at:
                at.append(self.index[text])
        self.libraries.append({"name": name, "version": version, "licence": licence, "url": url or "", "texts": at})

    def save(self, name):
        self.libraries.sort(key=lambda x: (x["name"].lower(), x["version"]))
        os.makedirs(os.path.dirname(f"{ROOT}/assets/licences/{name}"), exist_ok=True)
        path = f"{ROOT}/assets/licences/{name}.json"
        self.add("SubCast", "", "MIT with the Commons Clause", "https://github.com/GarmonBz/SubCast",
                 [read(f"{ROOT}/LICENSE.md")])
        self.libraries.insert(0, self.libraries.pop())
        with open(path, "w", encoding="utf8", newline="\n") as f:
            json.dump({"libraries": self.libraries, "texts": self.texts}, f, ensure_ascii=False, indent=0)
        print(name, len(self.libraries), "libraries,", len(self.texts), "texts,", os.path.getsize(path), "bytes")


def crate_texts(p):
    folder = os.path.dirname(p["manifest_path"])
    files = []
    for f in sorted(os.listdir(folder)):
        path = f"{folder}/{f}"
        if LICENCE.search(f) and not f.endswith((".rs", ".toml", ".html")):
            files += [path] if os.path.isfile(path) else sorted(
                x for x in glob.glob(path + "/**", recursive=True) if os.path.isfile(x))
    licence = p["license"] or ""
    # Where one of several may be chosen, the short MIT text is enough.
    if " AND " not in licence and ("OR" in licence or "/" in licence):
        if any(re.search("mit", os.path.basename(f), re.I) for f in files):
            files = [f for f in files if not re.search(r"apache|zlib|unlicense|isc|bsl|boost|0bsd|lgpl",
                                                       os.path.basename(f), re.I)]
    if files:
        return [read(f) for f in files]
    if "MIT" in licence:
        who = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in p["authors"]) or f"the authors of {p['name']}"
        return [standard("MIT").replace("[year] [fullname]", who)]
    return [standard(licence)]


def crates(book, target, package):
    out = subprocess.run(["cargo", "metadata", "--offline", "--locked", "--format-version", "1",
                          "--filter-platform", target], capture_output=True, check=True, cwd=ROOT).stdout
    meta = json.loads(out)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo, seen = [i for i, p in packages.items() if p["name"] == package], set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        p = packages[i]
        if p["source"]:
            book.add(p["name"], p["version"], p["license"] or "See the text",
                     p["repository"] or f"https://crates.io/crates/{p['name']}", crate_texts(p))
        for d in nodes[i]["deps"]:
            macro = any("proc-macro" in t["kind"] for t in packages[d["pkg"]]["targets"])
            if not macro and any(k["kind"] is None for k in d["dep_kinds"]):
                todo.append(d["pkg"])
    book.add("Rust standard library", "", "MIT OR Apache-2.0", "https://github.com/rust-lang/rust",
             [standard("MIT").replace("[year] [fullname]", "The Rust Project contributors")])


def jars(book, listing):
    found = set()
    for line in open(listing, encoding="utf8", errors="replace"):
        m = re.search(r"--- ([\w.\-]+):([\w.\-]+)(?::([\w.\-]+))?(?: -> ([\w.\-]+))?", line)
        if m and "(c)" not in line and (m[4] or m[3]):
            found.add((m[1], m[2], m[4] or m[3]))
    assert found, f"no libraries in {listing}"
    google = collections.defaultdict(list)
    for group, name, version in sorted(found):
        folder = f"{GRADLE}/{group}/{name}/{version}"
        for z in glob.glob(f"{folder}/*/*.aar"):
            with zipfile.ZipFile(z) as z:
                if "third_party_licenses.json" in z.namelist():
                    text = z.read("third_party_licenses.txt")
                    for title, at in json.loads(z.read("third_party_licenses.json")).items():
                        google[title].append(text[at["start"]:at["start"] + at["length"]].decode("utf8", "replace"))
        url = f"https://maven.google.com/web/index.html#{group}:{name}"
        if group == "com.google.android.gms":
            book.add(f"{group}:{name}", version, "Android Software Development Kit License",
                     "https://developer.android.com/studio/terms",
                     ["Google Play services. The terms are those of the Android Software Development Kit:\n"
                      "https://developer.android.com/studio/terms"])
            continue
        pom = "".join(map(read, glob.glob(f"{folder}/*/*.pom")))
        assert "Apache" in pom or group.startswith(APACHE_GROUPS), f"which licence has {group}:{name}?"
        if not group.startswith(("androidx.", "com.google.android")):
            url = f"https://central.sonatype.com/artifact/{group}/{name}"
        book.add(f"{group}:{name}", version, "Apache-2.0", url, [standard("Apache-2.0")])
    for title, texts in google.items():
        book.add(f"{title} (in Google's libraries)", "", "See the text", "", texts)


if len(sys.argv) != 2:
    sys.exit(__doc__)
windows, android = Book(), Book()
crates(windows, "x86_64-pc-windows-msvc", "subcast-desktop")
windows.save("windows")
crates(android, "aarch64-linux-android", "subcast-mobile")
jars(android, sys.argv[1])
# In a folder of its own, because the Android app takes whole folders.
android.save("android/licences")
