"""Downloads the newest stable release of Packagist's 71 most installed packages and of every package they require,
each into its own new folder. Run as `python3 -I fetch.py <empty folder>`. The archives are untrusted data: they are
only unpacked and read.
"""
import io
import json
import os
import sys
import time
import urllib.request
import zipfile

AGENT = {"User-Agent": "package-scan/1.0"}
LONGEST = 240


def fetched(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=60) as answer:
        return answer.read()


def newest(name):
    """The newest stable release, out of Packagist's list, whose entries hold only what differs from the one before."""
    whole = {}
    for entry in json.loads(fetched("https://repo.packagist.org/p2/%s.json" % name))["packages"][name]:
        for key, value in entry.items():
            if value == "__unset":
                whole.pop(key, None)
            else:
                whole[key] = value
        if "-" not in whole["version"].lstrip("v"):
            return dict(whole)
    return None


def required(release):
    return [name for name in (release.get("require") or {}) if "/" in name and not name.startswith("ext-")]


def main(folder):
    started = time.monotonic()
    index = os.path.join(folder, "index.json")
    if os.path.exists(index):
        state = json.load(open(index))
    else:
        popular = json.loads(fetched("https://packagist.org/explore/popular.json?per_page=100"))["packages"]
        names = [package["name"] for package in popular][:71]
        state = {"top": names, "queue": list(names), "packages": {}}
    while state["queue"] and time.monotonic() - started < LONGEST:
        name = state["queue"].pop(0)
        if name in state["packages"]:
            continue
        try:
            release = newest(name)
        except urllib.error.HTTPError as error:
            print(name, error.code)
            state["packages"][name] = {"require": [], "folder": None}
            continue
        entry = {"require": required(release), "folder": None, "version": release["version"]}
        dist = release.get("dist")
        if dist:
            url = dist["url"]
            if url.startswith("https://api.github.com/repos/"):
                owner, repository, _, reference = url[len("https://api.github.com/repos/"):].split("/", 3)
                url = "https://codeload.github.com/%s/%s/zip/%s" % (owner, repository, reference)
            entry["folder"] = "%03d" % len(state["packages"])
            zipfile.ZipFile(io.BytesIO(fetched(url))).extractall(os.path.join(folder, entry["folder"]))
        state["packages"][name] = entry
        state["queue"].extend(entry["require"])
        json.dump(state, open(index, "w"))
    json.dump(state, open(index, "w"))
    print("packages", len(state["packages"]), "left", len(state["queue"]))


main(sys.argv[1])
