"""The entry in the context menu of GNOME Files (#69). Loaded by nautilus-python."""

import subprocess

from gi.repository import GLib, GObject, Nautilus

LABELS = {
    "en": "Send to Paperless-AI Desktop",
    "de": "An Paperless-AI Desktop senden",
    "es": "Enviar a Paperless-AI Desktop",
    "fr": "Envoyer vers Paperless-AI Desktop",
    "it": "Invia a Paperless-AI Desktop",
    "ja": "Paperless-AI Desktop に送信",
    "nl": "Naar Paperless-AI Desktop sturen",
    "pl": "Wyślij do Paperless-AI Desktop",
    "pt": "Enviar para o Paperless-AI Desktop",
    "zh_CN": "发送到 Paperless-AI Desktop",
}


def label():
    # Such as ["de_DE.UTF-8", "de_DE", "de", "C"].
    for name in GLib.get_language_names():
        if name in LABELS:
            return LABELS[name]
    return LABELS["en"]


class PaperlessAiDesktopMenu(GObject.GObject, Nautilus.MenuProvider):
    # Before nautilus-python 4.0 the window comes first.
    def get_file_items(self, *args):
        files = args[-1]
        paths = [file.get_location().get_path() for file in files]
        # No path: a file the app cannot read, such as one in the trash or on a phone.
        if not paths or None in paths or any(file.is_directory() for file in files):
            return []
        item = Nautilus.MenuItem(
            name="PaperlessAiDesktop::Send", label=label(), icon="paperless-ai-desktop"
        )
        item.connect("activate", self.send, paths)
        return [item]

    def send(self, _item, paths):
        subprocess.Popen(["paperless-ai-desktop", "--send", *paths], start_new_session=True)
