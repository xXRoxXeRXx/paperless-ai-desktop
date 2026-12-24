"""Records post_document and tasks answers of a throwaway Paperless-ngx server as JSON fixtures.

Usage: python record.py <base_url> <api_version> <label> <out_dir> [scenarios...]
Scenarios: stored, duplicate, failed, unsupported, version, list (the last two API 10 only)
"""

import hashlib
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

USER, PASSWORD = "admin", "fixture-only-password"


def pdf(text: str) -> bytes:
    """A minimal valid one-page PDF showing `text`."""
    stream = f"BT /F1 24 Tf 72 720 Td ({text}) Tj ET".encode()
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R "
        b"/Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length " + str(len(stream)).encode() + b" >>\nstream\n" + stream + b"\nendstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


class Server:
    def __init__(self, base: str, api: int):
        self.base = base.rstrip("/")
        self.api = api
        self.token = None

    def call(self, method, path, body=None, headers=None, form=None):
        headers = dict(headers or {})
        headers["Accept"] = f"application/json; version={self.api}"
        if self.token:
            headers["Authorization"] = f"Token {self.token}"
        data = None
        if form is not None:
            boundary = uuid.uuid4().hex
            parts = []
            for name, (filename, content, ctype) in form.items():
                if filename is None:
                    head = f'--{boundary}\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n'
                else:
                    head = (f'--{boundary}\r\nContent-Disposition: form-data; name="{name}"; '
                            f'filename="{filename}"\r\nContent-Type: {ctype}\r\n\r\n')
                parts.append(head.encode() + content + b"\r\n")
            data = b"".join(parts) + f"--{boundary}--\r\n".encode()
            headers["Content-Type"] = f"multipart/form-data; boundary={boundary}"
        elif body is not None:
            data = json.dumps(body).encode()
            headers["Content-Type"] = "application/json"
        request = urllib.request.Request(self.base + path, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return response.status, {k.lower(): v for k, v in response.headers.items()}, response.read()
        except urllib.error.HTTPError as error:
            return error.code, {k.lower(): v for k, v in error.headers.items()}, error.read()

    def sign_in(self):
        status, _, body = self.call("POST", "/api/token/", {"username": USER, "password": PASSWORD})
        assert status == 200, (status, body)
        self.token = json.loads(body)["token"]


def exchange(method, path, status, headers, body, request_note=None):
    try:
        parsed = json.loads(body)
    except ValueError:
        parsed = body.decode(errors="replace")
    keep = {k: v for k, v in headers.items() if k in ("content-type", "x-api-version", "x-version")}
    entry = {"request": f"{method} {path}", "status": status, "headers": keep, "body": parsed}
    if request_note:
        entry["request_note"] = request_note
    return entry


def upload_version(server, document_id, filename, content, label):
    path = f"/api/documents/{document_id}/update_version/"
    form = {"version_label": (None, label.encode(), None), "document": (filename, content, "application/pdf")}
    status, headers, body = server.call("POST", path, form=form)
    return exchange("POST", path, status, headers, body,
                    "multipart fields 'version_label' and 'document'"), status, body


def upload(server, filename, content, ctype="application/pdf"):
    status, headers, body = server.call("POST", "/api/documents/post_document/", form={"document": (filename, content, ctype)})
    return exchange("POST", "/api/documents/post_document/", status, headers, body,
                    "multipart field 'document' only, no metadata"), status, body


def poll(server, task_id, keep_first_pending=False, timeout=300):
    path = "/api/tasks/?" + urllib.parse.urlencode({"task_id": task_id})
    first = None
    deadline = time.time() + timeout
    while time.time() < deadline:
        status, headers, body = server.call("GET", path)
        entry = exchange("GET", path, status, headers, body)
        tasks = json.loads(body)
        tasks = tasks if isinstance(tasks, list) else tasks.get("results", [])
        state = str(tasks[0]["status"]).lower() if tasks else "missing"
        if state in ("pending", "started", "missing"):
            if first is None and tasks:
                first = entry
            time.sleep(0.5)
            continue
        return (first if keep_first_pending else None), entry
    raise TimeoutError(task_id)


def main():
    base, api, label, out_dir, *scenarios = sys.argv[1:]
    api = int(api)
    server = Server(base, api)
    server.sign_in()
    _, headers, _ = server.call("GET", "/api/ui_settings/")
    version = headers.get("x-version")
    meta = {"server": label, "paperless_ngx_version": version, "x_api_version": headers.get("x-api-version"),
            "requested_api_version": api, "recorded": time.strftime("%Y-%m-%d")}
    os.makedirs(out_dir, exist_ok=True)
    run = uuid.uuid4().hex[:8]

    def save(name, exchanges, note, **extra):
        path = os.path.join(out_dir, f"{label}-{name}.json")
        with open(path, "w", encoding="utf-8", newline="\n") as file:
            json.dump({**meta, "scenario": name, "note": note, **extra, "exchanges": exchanges}, file, indent=2, ensure_ascii=False)
            file.write("\n")
        print("wrote", path)

    original = pdf(f"Fixture original {label} {run}")
    if "stored" in scenarios or "duplicate" in scenarios:
        up, _, body = upload(server, "invoice-original.pdf", original)
        task_id = json.loads(body)
        pending, done = poll(server, task_id, keep_first_pending=True)
        exchanges = [up] + ([pending] if pending else []) + [done]
        save("stored", exchanges, "A new PDF: upload, a pending/started poll if one was seen, the final task.")
        if "duplicate" in scenarios:
            up, _, body = upload(server, "invoice-again.pdf", original)
            _, done = poll(server, json.loads(body))
            exchanges = [up, done]
            tasks = done["body"] if isinstance(done["body"], list) else done["body"].get("results", [])
            # When the server kept the duplicate, also record the new Document (duplicate_documents).
            task = tasks[0] if tasks else {}
            ids = task.get("related_document_ids") or ([task["related_document"]] if task.get("related_document") else [])
            for doc_id in ids:
                path = f"/api/documents/{doc_id}/"
                status, headers, body = server.call("GET", path)
                exchanges.append(exchange("GET", path, status, headers, body))
            save("duplicate", exchanges, "The same PDF uploaded again under another name.")
    if "failed" in scenarios:
        up, _, body = upload(server, "broken.pdf", b"%PDF-1.4\nthis is not really a pdf\n")
        _, done = poll(server, json.loads(body))
        save("failed", [up, done], "A file that claims to be a PDF but cannot be parsed.")
    if "version" in scenarios:
        root_pdf = pdf(f"Fixture versioned {label} {run}")
        up, _, body = upload(server, "contract.pdf", root_pdf)
        _, done = poll(server, json.loads(body))
        tasks = done["body"] if isinstance(done["body"], list) else done["body"].get("results", [])
        root_id = tasks[0]["result_data"]["document_id"]
        exchanges = [up, done]
        vup, _, body = upload_version(server, root_id, "contract.pdf", pdf(f"Fixture version two {label} {run}"),
                                      "Updated by Paperless-AI Desktop")
        _, vdone = poll(server, json.loads(body))
        exchanges += [vup, vdone]
        lookup = urllib.parse.urlencode({"checksum__iexact": hashlib.sha256(root_pdf).hexdigest(),
                                         "fields": "id", "ordering": "id", "page_size": "1"})
        for path in (f"/api/documents/{root_id}/", f"/api/documents/?{lookup}"):
            status, headers, body = server.call("GET", path)
            exchanges.append(exchange("GET", path, status, headers, body))
        mup, _, _ = upload_version(server, 999999, "contract.pdf", b"%PDF-1.4", "x")
        exchanges.append(mup)
        save("version", exchanges, "A new PDF, then a Document Version of it: version task, the root Document "
             "with its versions, the checksum lookup of the first upload, and update_version of a missing id.")
    if "list" in scenarios:
        # Needs a server without Documents, so the pages hold only these two.
        files = {name: pdf(f"Fixture list {name} {label} {run}") for name in ("first", "second", "version")}

        def store(filename, content):
            _, _, body = upload(server, filename, content)
            _, done = poll(server, json.loads(body))
            return done["body"]["results"][0]["result_data"]["document_id"]

        def get(query):
            path = "/api/documents/?" + urllib.parse.urlencode(query)
            status, headers, body = server.call("GET", path)
            exchanges.append(exchange("GET", path, status, headers, body))
            return exchanges[-1]["body"]

        exchanges = []
        first, second = store("first.pdf", files["first"]), store("second.pdf", files["second"])
        _, _, body = upload_version(server, first, "first.pdf", files["version"], "Updated by Paperless-AI Desktop")
        poll(server, json.loads(body))
        page = {"fields": "id,modified,versions", "ordering": "id", "page_size": "1"}
        listed = get(page)
        for number in ("2", "3"):
            get({**page, "page": number})
        get({**page, "modified__gte": listed["results"][0]["modified"]})
        server.call("DELETE", f"/api/documents/{second}/")
        get({"fields": "id", "ordering": "id", "page_size": "1"})
        save("list", exchanges, "Two PDFs, then a Document Version of the first: the Document list in pages of one, a page "
             "past the end, the Documents modified since the first one, and the ids after the second went to the trash.",
             sha256={name: hashlib.sha256(content).hexdigest() for name, content in files.items()})
    if "unsupported" in scenarios:
        up, _, _ = upload(server, "tool.exe", b"MZ\x90\x00not a document", "application/octet-stream")
        save("unsupported", [up], "A file type Paperless-ngx does not consume, refused at upload.")


if __name__ == "__main__":
    main()
