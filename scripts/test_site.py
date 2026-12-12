"""Exercise the installed-style CLI, its HTTP routes and the shipped bilingual site."""
import argparse
import contextlib
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time
from html.parser import HTMLParser
from urllib.error import HTTPError, URLError
from urllib.parse import unquote, urljoin, urlsplit
from urllib.request import urlopen


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.hrefs = []

    def handle_starttag(self, tag, attrs):
        attribute = {"a": "href", "link": "href", "script": "src", "img": "src"}.get(tag)
        if attribute and (url := dict(attrs).get(attribute)):
            self.hrefs.append(url)


def check_links(directory):
    missing = []
    for html in directory.rglob("*.html"):
        page = "/" + html.relative_to(directory).as_posix().removesuffix("index.html")
        links = Links()
        links.feed(html.read_text(encoding="utf-8"))
        for href in links.hrefs:
            target = urlsplit(urljoin("http://example.test" + page, href))
            if target.netloc != "example.test" or target.scheme != "http":
                continue
            dest = directory / unquote(target.path).lstrip("/")
            if not dest.is_file() and not (dest / "index.html").is_file():
                missing.append(f"{page} -> {href}")
    if missing:
        raise AssertionError("\n".join(missing))


def get(url):
    with urlopen(url, timeout=3) as response:
        return response.read().decode()


def await_page(process, url, content):
    deadline = time.monotonic() + 35
    while process.poll() is None and time.monotonic() < deadline:
        try:
            html = get(url)
            if content in html:
                return html
        except (URLError, ConnectionError, TimeoutError):
            pass
        time.sleep(0.15)
    raise RuntimeError(f"{url} did not serve {content!r}, process status {process.poll()}")


@contextlib.contextmanager
def server(cli, project, command):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    # Keep stdout inherited so that a failed CI job shows its server/build logs.
    process = subprocess.Popen([cli, "--root", project, command, "--port", str(port)])
    try:
        yield process, f"http://127.0.0.1:{port}"
    finally:
        process.terminate()
        process.wait(timeout=15)


def check_diagnostics(cli, project):
    docs = project / "docs"
    docs.mkdir(parents=True)
    config = project / "novel.toml"
    page = docs / "index.md"
    page.write_text("---\ndescription: Example\n---\n# Original\n", encoding="utf-8")
    subprocess.run([cli, "--root", project, "build"], check=True)
    published = project / "dist/index.html"
    original = published.read_bytes()

    def expect_failure(*messages):
        result = subprocess.run(
            [cli, "--root", project, "check"],
            env=dict(os.environ, RUST_LOG="warn", RUST_BACKTRACE="0"),
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
        )
        assert result.returncode != 0, result.stdout
        for message in messages:
            assert message in result.stdout, result.stdout
        assert published.read_bytes() == original

    page.write_text("# Changed\n\n[Missing](/absent)\n", encoding="utf-8")
    for enabled in ("true", "false"):
        config.write_text(f"[markdown]\ncheck_dead_links = {enabled}\n", encoding="utf-8")
        expect_failure("Dead link:", "/absent", "Missing description:", "2 issue(s) found")

    page.write_text("---\ndescription: Example\n---\n# Changed\n", encoding="utf-8")
    asset = docs / "assets/main.js"
    asset.parent.mkdir()
    asset.write_text("duplicate", encoding="utf-8")
    expect_failure("Conflicting output", "main.js")
    asset.unlink()

    posts = docs / "posts"
    posts.mkdir()
    (posts / "example.md").write_text("---\ndescription: Example\n---\n# Post\n", encoding="utf-8")
    collection = posts / "_collection.toml"
    collection.write_text('list_layout = "missing-list"', encoding="utf-8")
    expect_failure("missing-list.html")
    collection.write_text('list_layout = "list"', encoding="utf-8")
    subprocess.run([cli, "--root", project, "check"], check=True)
    assert published.read_bytes() == original
    assert not (project / "dist/posts").exists()


def run(cli, root):
    def command(project, *args):
        subprocess.run([cli, "--root", project, *args], check=True)

    check_diagnostics(cli, root / "diagnostics")
    command(root, "init", "starter")
    project = root / "starter"
    command(project, "build")
    command(project, "check")
    check_links(project / "dist")
    config = project / "novel.toml"
    with server(cli, project, "dev") as (dev, url):
        await_page(dev, url + "/", "__livereload.js")
        await_page(dev, url + "/guide/getting-started/", "Getting Started")
        assert "EventSource" in get(url + "/__livereload.js")
        new_docs = project / "content"
        shutil.copytree(project / "docs", new_docs)
        config.write_text(config.read_text(encoding="utf-8")
                          .replace('docs_dir = "docs"', 'docs_dir = "content"')
                          .replace('output_dir = "dist"', 'output_dir = "site"')
                          .replace('base = "/"', 'base = "/manual/"'), encoding="utf-8")
        await_page(dev, url + "/manual/guide/getting-started/", "__livereload.js")
        guide = new_docs / "guide/getting-started.md"
        with guide.open("a", encoding="utf-8") as f:
            f.write("\n\nWatched the new source directory.\n")
        await_page(dev, url + "/manual/guide/getting-started/", "Watched the new source directory.")
    with server(cli, project, "preview") as (preview, url):
        html = await_page(preview, url + "/manual/", "starter")
        assert "__livereload.js" not in html
        assert "Watched the new source directory." in get(url + "/manual/guide/getting-started/")
        assert get(url + "/manual/assets/main.js")
        try:
            get(url + "/manual/missing-page")
        except HTTPError as e:
            assert e.code == 404
        else:
            raise AssertionError("Missing pages must return HTTP 404")

    repository = Path(__file__).resolve().parents[1]
    sample = root / "bilingual"
    shutil.copytree(repository / "docs", sample / "docs")
    shutil.copy2(repository / "novel.toml", sample)
    command(sample, "build")
    command(sample, "check")
    check_links(sample / "dist")
    for locale in ("en", "zh"):
        assert (sample / f"dist/{locale}/posts/page/2/index.html").is_file()
        page = (sample / f"dist/{locale}/guide/index.html").read_text(encoding="utf-8")
        assert f'lang="{locale}"' in page


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    if os.name == "nt" and not binary.suffix:
        binary = binary.with_suffix(".exe")
    with tempfile.TemporaryDirectory(prefix="novel-cli-smoke-") as temporary:
        run(binary, Path(temporary))
