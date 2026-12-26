"""Read one public website URL as a JSON string on stdin. Save Markdown in cwd."""
import http.client
import ipaddress
import json
import re
import socket
import ssl
import sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import quote, urljoin, urlsplit, urlunsplit
from uuid import uuid4

MAX_BYTES = 5 * 1024 * 1024


class PageText(HTMLParser):
    hidden = {"head", "script", "style", "template", "noscript", "svg", "nav", "footer"}
    blocks = {"p", "div", "section", "main", "article", "blockquote", "pre", "tr", "ul", "ol"}

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.ignore = []
        self.lines = []
        self.parts = []
        self.prefix = ""
        self.title_parts = []

    def flush(self):
        text = " ".join("".join(self.parts).split())
        if text:
            # Keep page text literal in Markdown preview, including raw HTML and images.
            text = re.sub(r"([\\`*_\[\]<>#!|])", r"\\\1", text)
            self.lines.append(self.prefix + text)
        self.parts = []
        self.prefix = ""

    def handle_starttag(self, tag, attrs):
        if tag in self.hidden or tag == "title":
            self.ignore.append(tag)
        if self.ignore:
            return
        if tag in self.blocks or tag in {"br", "li"} or re.fullmatch(r"h[1-6]", tag):
            self.flush()
        if re.fullmatch(r"h[1-6]", tag):
            self.prefix = "#" * int(tag[1]) + " "
        elif tag == "li":
            self.prefix = "- "
        elif tag in {"td", "th"}:
            self.parts.append(" ")

    def handle_endtag(self, tag):
        if self.ignore:
            if tag in self.ignore:
                del self.ignore[len(self.ignore) - 1 - self.ignore[::-1].index(tag):]
            return
        if tag in self.blocks or tag == "li" or re.fullmatch(r"h[1-6]", tag):
            self.flush()

    def handle_data(self, data):
        if "title" in self.ignore:
            self.title_parts.append(data)
        elif not self.ignore:
            self.parts.append(data)


def fetch_page(url, allow_url=None):
    for _ in range(6):
        if allow_url and not allow_url(url):
            raise ValueError("URL is outside the selected site.")
        parts = urlsplit(url)
        if parts.scheme not in ("https", "http") or not parts.hostname or parts.username is not None or parts.password is not None:
            raise ValueError("Enter a public HTTP or HTTPS URL without credentials.")
        host = parts.hostname.encode("idna").decode("ascii")
        port = parts.port or (443 if parts.scheme == "https" else 80)
        addresses = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
        ips = [ipaddress.ip_address(item[4][0]) for item in addresses]
        if not ips or any(not ip.is_global or ip.is_multicast for ip in ips):
            raise ValueError("Only public websites are supported.")
        # Connect only to a checked address; keep the original hostname for TLS.
        for ip in ips:
            try:
                sock = socket.create_connection((str(ip), port), timeout=8)
                break
            except OSError:
                if ip == ips[-1]:
                    raise
        conn = http.client.HTTPConnection(host, port, timeout=8)
        try:
            conn.sock = sock
            if parts.scheme == "https":
                conn.sock = ssl.create_default_context().wrap_socket(sock, server_hostname=host)
            path = urlunsplit(("", "", parts.path or "/", parts.query, ""))
            conn.request("GET", quote(path, safe="/%:?=&;+,$@!~*'()-"), headers={"User-Agent": "Koala-Website-to-Markdown/1.0", "Accept": "text/html,text/plain,application/xhtml+xml"})
            response = conn.getresponse()
            if response.status in (301, 302, 303, 307, 308):
                location = response.getheader("Location")
                if not location:
                    raise ValueError("The website returned an empty redirect.")
                url = urljoin(url, location)
                continue
            if not 200 <= response.status < 300:
                raise ValueError(f"The website returned HTTP {response.status}.")
            kind = response.headers.get_content_type()
            if kind not in ("text/html", "application/xhtml+xml", "text/plain"):
                raise ValueError(f"Expected a text page, received {kind}.")
            data = response.read(MAX_BYTES + 1)
            if len(data) > MAX_BYTES:
                raise ValueError("Page exceeds the 5 MiB limit.")
            return url, kind, data.decode(response.headers.get_content_charset() or "utf-8", errors="replace")
        finally:
            conn.close()
    raise ValueError("Too many redirects.")


def scrape(url, folder):
    if not isinstance(url, str):
        raise ValueError("Pass one website URL as text.")
    source, kind, data = fetch_page(url.strip())
    title = urlsplit(source).hostname
    if kind == "text/plain":
        body = "\n".join("    " + line for line in data.strip().splitlines()) if data.strip() else ""
    else:
        page = PageText()
        page.feed(data)
        page.close()
        page.flush()
        title = " ".join("".join(page.title_parts).split()) or title
        body = "\n\n".join(page.lines)
    if not body:
        raise ValueError("The page has no readable text.")
    heading = re.sub(r"([\\`*_\[\]<>#!|])", r"\\\1", title)
    markdown = f"# {heading}\n\nSource: <{quote(source, safe=':/%?=&;+,$@!~*()-')}>\n\n{body}\n"
    stem = re.sub(r"[^\w-]+", "-", title).strip("-")[:48] or "page"
    path = folder / f"{stem}-{uuid4().hex[:12]}.md"
    with path.open("x", encoding="utf-8") as output:
        try:
            output.write(markdown)
            output.flush()
        except OSError:
            output.close()
            path.unlink()
            raise
    return {"source": source, "file": str(path), "title": title}


if __name__ == "__main__":
    try:
        print(json.dumps(scrape(json.load(sys.stdin), Path.cwd()), ensure_ascii=False))
    except (OSError, ValueError, LookupError, http.client.HTTPException) as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
