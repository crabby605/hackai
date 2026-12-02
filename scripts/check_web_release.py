#!/usr/bin/env python3
"""Check assets referenced by live Next.js HTML through the public proxy."""

from argparse import ArgumentParser
from html.parser import HTMLParser
from urllib.error import HTTPError
from urllib.parse import urljoin, urlsplit
from urllib.request import urlopen


class NextAssets(HTMLParser):
    def __init__(self):
        super().__init__()
        self.assets = {}

    def handle_starttag(self, tag, attrs):
        attributes = dict(attrs)
        path = None
        expected = None
        if tag == "link" and "stylesheet" in (attributes.get("rel") or "").split():
            path = attributes.get("href")
            expected = {"text/css"}
        elif tag == "script":
            path = attributes.get("src")
            expected = {"application/javascript", "text/javascript", "application/x-javascript"}
        if path and urlsplit(path).path.startswith("/_next/static/"):
            self.assets[path] = expected


def check_release(origin, page):
    page_url = urljoin(origin, page)
    with urlopen(page_url, timeout=15) as response:
        if response.geturl() != page_url or response.headers.get_content_type() != "text/html":
            raise ValueError(f"{page_url} did not serve HTML directly")
        parser = NextAssets()
        parser.feed(response.read().decode("utf-8"))
    extensions = {urlsplit(path).path.rsplit(".", 1)[-1] for path in parser.assets}
    if not {"css", "js"} <= extensions:
        raise ValueError(f"{page_url} did not reference both Next.js CSS and JavaScript")
    for path, expected in parser.assets.items():
        asset = urljoin(origin, path)
        if urlsplit(asset)[:2] != urlsplit(origin)[:2]:
            raise ValueError(f"{page_url} references an unexpected asset origin")
        with urlopen(asset, timeout=15) as response:
            if response.geturl() != asset:
                raise ValueError(f"{asset} unexpectedly redirected")
            kind = response.headers.get_content_type()
            if kind not in expected or not response.read(1):
                raise ValueError(f"{asset} returned {kind} or an empty body")
    print(f"Verified {len(parser.assets)} Next.js assets through {page_url}")


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("origin")
    parser.add_argument("--page", default="/downloads")
    args = parser.parse_args()
    try:
        check_release(args.origin, args.page)
    except HTTPError as error:
        parser.exit(1, f"Web release check failed: {error.url} returned HTTP {error.code}\n")
    except (OSError, ValueError) as error:
        parser.exit(1, f"Web release check failed: {error}\n")


if __name__ == "__main__":
    main()
