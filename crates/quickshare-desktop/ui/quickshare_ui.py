#!/usr/bin/env python3
"""Material 3 Quick Share Desktop UI for Ubuntu (GTK4 + Libadwaita).

Modeled after Google's Quick Share for Windows:
- Top bar with Quick Share logo, Google Account avatar button, and Settings gear button
- Two-column desktop dashboard with left visibility/device panel & right drag-and-drop zone
- Dedicated Settings page (Gtk.Stack) for Device Name, Visibility, Google Account, and Health
"""
import argparse
from datetime import datetime
import json
import os
import subprocess
import sys
import threading

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, Gio, GLib, Gtk  # noqa: E402

MATERIAL_CSS = """
window {
    background-color: #1f1f1f;
    color: #e3e3e3;
}
.qs-card {
    background-color: #28292a;
    border-radius: 20px;
    padding: 18px;
}
.qs-dropzone {
    background-color: #242628;
    border: 2px dashed #5f6368;
    border-radius: 24px;
    padding: 32px 24px;
    transition: all 150ms ease;
}
.qs-dropzone-active {
    background-color: #1d2b3a;
    border: 2px dashed #a8c7fa;
}
.qs-icon-btn {
    background-color: #28292a;
    color: #e3e3e3;
    border-radius: 999px;
    min-width: 38px;
    min-height: 38px;
    padding: 6px;
}
.qs-icon-btn:hover {
    background-color: #35373a;
}
.qs-avatar-btn {
    background-color: #004a77;
    color: #c2e7ff;
    border-radius: 999px;
    min-width: 38px;
    min-height: 38px;
    font-weight: 700;
    font-size: 14px;
}
.qs-avatar-btn:hover {
    background-color: #00639b;
}
.qs-pin-pill {
    background-color: #004a77;
    color: #c2e7ff;
    border-radius: 999px;
    padding: 4px 14px;
    font-weight: 700;
    font-size: 13px;
}
.qs-badge-ok {
    background-color: #143625;
    color: #81c995;
    border-radius: 999px;
    padding: 2px 10px;
    font-size: 12px;
    font-weight: 600;
}
.qs-badge-warn {
    background-color: #422c14;
    color: #fdd663;
    border-radius: 999px;
    padding: 2px 10px;
    font-size: 12px;
    font-weight: 600;
}
.qs-badge-opt {
    background-color: #303134;
    color: #9aa0a6;
    border-radius: 999px;
    padding: 2px 10px;
    font-size: 12px;
}
.qs-primary-btn {
    background-color: #a8c7fa;
    color: #062e6f;
    border-radius: 999px;
    padding: 10px 22px;
    font-weight: 700;
}
.qs-primary-btn:hover {
    background-color: #c2d7fb;
}
.qs-secondary-btn {
    background-color: #303134;
    color: #e3e3e3;
    border-radius: 999px;
    padding: 10px 20px;
    font-weight: 600;
}
.qs-secondary-btn:hover {
    background-color: #3c4043;
}
button.qs-close-btn:hover {
    background-color: #5c1919;
    color: #f28b82;
}
.qs-title {
    font-size: 20px;
    font-weight: 700;
}
.qs-heading {
    font-size: 16px;
    font-weight: 700;
}
.qs-subtitle {
    color: #9aa0a6;
    font-size: 13px;
}
entry.qs-entry {
    background-color: #1f1f1f;
    color: #e3e3e3;
    border: 1px solid #5f6368;
    border-radius: 12px;
    padding: 8px 12px;
}
.qs-thumb {
    border-radius: 10px;
}
.qs-file-pill {
    border-radius: 10px;
    min-width: 48px;
    min-height: 48px;
    font-weight: 700;
    font-size: 12px;
}
.qs-type-pdf { background-color: #5c1919; color: #f28b82; }
.qs-type-doc { background-color: #174ea6; color: #a8c7fa; }
.qs-type-video { background-color: #4a235a; color: #d7aefb; }
.qs-type-audio { background-color: #0d4746; color: #78d9ec; }
.qs-type-archive { background-color: #4d3800; color: #fdd663; }
.qs-type-other { background-color: #3c4043; color: #e3e3e3; }
button.qs-chip {
    background-color: #2b2b2b;
    color: #c4c7c5;
    border-radius: 999px;
    padding: 6px 14px;
    font-size: 13px;
    font-weight: 600;
}
button.qs-chip-active {
    background-color: #a8c7fa;
    color: #062e6f;
    border-radius: 999px;
    padding: 6px 14px;
    font-size: 13px;
    font-weight: 700;
}
"""


def apply_css():
    provider = Gtk.CssProvider()
    provider.load_from_data(MATERIAL_CSS.encode("utf-8"))
    Gtk.StyleContext.add_provider_for_display(
        Gdk.Display.get_default(),
        provider,
        Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION,
    )


def load_logo(size=40):
    asset_path = os.path.join(os.path.dirname(__file__), "..", "assets", "quickshare.svg")
    if os.path.exists(asset_path):
        img = Gtk.Image.new_from_file(asset_path)
    else:
        img = Gtk.Image.new_from_icon_name("network-wireless-symbolic")
    img.set_pixel_size(size)
    return img


class AcceptPromptApp(Adw.Application):
    def __init__(self, payload):
        super().__init__(application_id="org.quickshare.prompt")
        self.payload = payload
        self.accepted = False

    def do_activate(self):
        apply_css()
        win = Adw.ApplicationWindow(application=self)
        win.set_title("Quick Share")
        win.set_default_size(420, -1)
        win.set_resizable(False)

        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16)
        root.set_margin_top(24)
        root.set_margin_bottom(24)
        root.set_margin_start(24)
        root.set_margin_end(24)

        header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=14)
        header.append(load_logo(44))
        title_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        title = Gtk.Label(label=self.payload.get("sender_name", "Nearby Device"), xalign=0)
        title.add_css_class("qs-title")
        files = self.payload.get("files", [])
        noun = "file" if len(files) == 1 else "files"
        sub = Gtk.Label(label=f"wants to share {len(files)} {noun}", xalign=0)
        sub.add_css_class("qs-subtitle")
        title_box.append(title)
        title_box.append(sub)
        header.append(title_box)
        root.append(header)

        pin = self.payload.get("pin_code", "")
        if pin:
            pin_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
            pin_lbl = Gtk.Label(label=f"Verification PIN: {pin}")
            pin_lbl.add_css_class("qs-pin-pill")
            pin_row.append(pin_lbl)
            root.append(pin_row)

        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        card.add_css_class("qs-card")
        for f in files[:5]:
            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            name_lbl = Gtk.Label(label=f["name"], xalign=0, hexpand=True)
            name_lbl.set_ellipsize(3)
            size_lbl = Gtk.Label(label=f["size_human"])
            size_lbl.add_css_class("qs-subtitle")
            row.append(name_lbl)
            row.append(size_lbl)
            card.append(row)
        if len(files) > 5:
            more = Gtk.Label(label=f"...and {len(files) - 5} more", xalign=0)
            more.add_css_class("qs-subtitle")
            card.append(more)
        root.append(card)

        actions = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        actions.set_halign(Gtk.Align.END)
        decline_btn = Gtk.Button(label="Decline")
        decline_btn.add_css_class("qs-secondary-btn")
        decline_btn.connect("clicked", lambda *_: win.close())

        accept_btn = Gtk.Button(label="Accept")
        accept_btn.add_css_class("qs-primary-btn")

        def on_accept(*_):
            self.accepted = True
            win.close()

        accept_btn.connect("clicked", on_accept)
        actions.append(decline_btn)
        actions.append(accept_btn)
        root.append(actions)

        win.set_content(root)
        win.present()


class SendSheetApp(Adw.Application):
    def __init__(self, payload):
        super().__init__(application_id="org.quickshare.send")
        self.payload = payload
        self.exit_code = 1
        self.selected_key = ""

    def do_activate(self):
        apply_css()
        win = Adw.ApplicationWindow(application=self)
        win.set_title("Quick Share")
        win.set_default_size(440, -1)
        win.set_resizable(False)

        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16)
        root.set_margin_top(24)
        root.set_margin_bottom(24)
        root.set_margin_start(24)
        root.set_margin_end(24)

        file_count = self.payload.get("file_count", 1)
        noun = "file" if file_count == 1 else "files"
        header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=14)
        header.append(load_logo(44))
        tbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        title = Gtk.Label(label=f"Share {file_count} {noun}", xalign=0)
        title.add_css_class("qs-title")
        peers = self.payload.get("peers", [])
        sub_text = "Select a nearby device" if peers else "Looking for nearby devices..."
        sub = Gtk.Label(label=sub_text, xalign=0)
        sub.add_css_class("qs-subtitle")
        tbox.append(title)
        tbox.append(sub)
        header.append(tbox)
        if not peers:
            spinner = Gtk.Spinner()
            spinner.start()
            header.append(spinner)
        root.append(header)

        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        card.add_css_class("qs-card")
        if not peers:
            empty = Gtk.Label(
                label="No reachable devices found yet.\nMake sure Quick Share is open on your phone.",
                xalign=0,
            )
            empty.add_css_class("qs-subtitle")
            card.append(empty)
        else:
            first_btn = None
            for p in peers:
                row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
                btn = Gtk.CheckButton(group=first_btn)
                if first_btn is None:
                    first_btn = btn
                    btn.set_active(True)
                    self.selected_key = p["key"]
                btn.connect("toggled", self._on_select, p["key"])
                name_lbl = Gtk.Label(label=p["name"], xalign=0, hexpand=True)
                badge = Gtk.Label(label=p["transport"])
                badge.add_css_class("qs-badge-opt")
                row.append(btn)
                row.append(name_lbl)
                row.append(badge)
                card.append(row)
        root.append(card)

        actions = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        actions.set_halign(Gtk.Align.END)

        cancel_btn = Gtk.Button(label="Cancel")
        cancel_btn.add_css_class("qs-secondary-btn")
        cancel_btn.connect("clicked", lambda *_: win.close())

        rescan_btn = Gtk.Button(label="Scan Again")
        rescan_btn.add_css_class("qs-secondary-btn")

        def on_rescan(*_):
            self.exit_code = 2
            win.close()

        rescan_btn.connect("clicked", on_rescan)
        actions.append(cancel_btn)
        actions.append(rescan_btn)

        if peers:
            send_btn = Gtk.Button(label="Send")
            send_btn.add_css_class("qs-primary-btn")

            def on_send(*_):
                self.exit_code = 0
                win.close()

            send_btn.connect("clicked", on_send)
            actions.append(send_btn)

        root.append(actions)
        win.set_content(root)
        win.present()

    def _on_select(self, btn, key):
        if btn.get_active():
            self.selected_key = key


class DashboardApp(Adw.Application):
    """Windows Quick Share-inspired desktop window with Drag & Drop, Google Account icon, and Settings page."""

    def __init__(self, payload, exe_path):
        super().__init__(application_id="org.quickshare.dashboard")
        self.payload = payload
        self.exe_path = exe_path
        self.win = None
        self.toast_overlay = None
        self.stack = None
        self.status_lbl = None
        self.device_lbl = None
        self.selected_files = []
        self.discovered_peers = []
        self.selected_peer = None
        self.scanning = False
        self.sending = False
        self.send_result = None
        self.hotspot_info = None
        self.send_page_box = None

    def _toast(self, message):
        if self.toast_overlay is not None:
            self.toast_overlay.add_toast(Adw.Toast.new(message))

    def do_activate(self):
        apply_css()
        self.win = Adw.ApplicationWindow(application=self)
        self.win.set_title("Quick Share")
        self.win.set_icon_name("org.quickshare.dashboard")
        self.win.set_default_size(740, 480)

        outer = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)

        # Top Bar (Windows Quick Share style: Logo + Title | Google Account Avatar + Settings Gear)
        topbar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        topbar.set_margin_top(16)
        topbar.set_margin_bottom(12)
        topbar.set_margin_start(22)
        topbar.set_margin_end(22)

        topbar.append(load_logo(34))
        brand = Gtk.Label(label="Quick Share", xalign=0, hexpand=True)
        brand.add_css_class("qs-title")
        topbar.append(brand)

        # Received History icon button
        hist_btn = Gtk.Button()
        hist_btn.set_icon_name("document-open-recent-symbolic")
        hist_btn.add_css_class("qs-icon-btn")
        hist_btn.set_tooltip_text("Received files history")
        hist_btn.connect(
            "clicked",
            lambda *_: self.stack.set_visible_child_name(
                "main" if self.stack.get_visible_child_name() == "history" else "history"
            ),
        )
        topbar.append(hist_btn)

        # Google Account Avatar / Sign-in icon button
        acct = self.payload.get("google_email")
        if acct:
            acct_btn = Gtk.Button(label=acct[0].upper())
            acct_btn.add_css_class("qs-avatar-btn")
            acct_btn.set_tooltip_text(f"Signed in as {acct}")
        else:
            acct_btn = Gtk.Button()
            acct_btn.set_icon_name("avatar-default-symbolic")
            acct_btn.add_css_class("qs-icon-btn")
            acct_btn.set_tooltip_text("Google Account (Not signed in)")
        acct_btn.connect("clicked", lambda *_: self.stack.set_visible_child_name("settings"))
        topbar.append(acct_btn)

        # Settings Gear icon button
        settings_btn = Gtk.Button()
        settings_btn.set_icon_name("emblem-system-symbolic")
        settings_btn.add_css_class("qs-icon-btn")
        settings_btn.set_tooltip_text("Settings")
        settings_btn.connect(
            "clicked",
            lambda *_: self.stack.set_visible_child_name(
                "main" if self.stack.get_visible_child_name() == "settings" else "settings"
            ),
        )
        topbar.append(settings_btn)

        sep = Gtk.Separator(orientation=Gtk.Orientation.VERTICAL)
        sep.set_margin_top(8)
        sep.set_margin_bottom(8)
        topbar.append(sep)

        # Minimize to tray (hides dashboard window while keeping tray daemon running)
        min_btn = Gtk.Button()
        min_btn.set_icon_name("window-minimize-symbolic")
        min_btn.add_css_class("qs-icon-btn")
        min_btn.set_tooltip_text("Minimize to tray")
        min_btn.connect("clicked", lambda *_: self.win.close())
        topbar.append(min_btn)

        # Close dashboard window (tray daemon remains active)
        close_btn = Gtk.Button()
        close_btn.set_icon_name("window-close-symbolic")
        close_btn.add_css_class("qs-icon-btn")
        close_btn.add_css_class("qs-close-btn")
        close_btn.set_tooltip_text("Close window (keep running in tray)")
        close_btn.connect("clicked", lambda *_: self.win.close())
        topbar.append(close_btn)

        handle = Gtk.WindowHandle()
        handle.set_child(topbar)
        outer.append(handle)

        # Stack: Main Desktop View <-> History Page <-> Settings Page
        self.stack = Gtk.Stack()
        self.stack.set_transition_type(Gtk.StackTransitionType.SLIDE_LEFT_RIGHT)
        self.stack.add_named(self._build_main_page(), "main")
        self.stack.add_named(self._build_send_page(), "send")
        self.stack.add_named(self._build_history_page(), "history")
        self.stack.add_named(self._build_settings_page(), "settings")
        self.stack.set_visible_child_name("main")

        outer.append(self.stack)
        self.toast_overlay = Adw.ToastOverlay()
        self.toast_overlay.set_child(outer)
        self.win.set_content(self.toast_overlay)
        self.win.present()

    def _build_main_page(self):
        main_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=18)
        main_box.set_margin_top(6)
        main_box.set_margin_bottom(22)
        main_box.set_margin_start(22)
        main_box.set_margin_end(22)
        main_box.set_vexpand(True)

        # Left Column: Device identity + Visibility quick card + Received Files
        left = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        left.set_size_request(265, -1)

        vis_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        vis_card.add_css_class("qs-card")
        vis_lbl = Gtk.Label(label="Receiving status", xalign=0)
        vis_lbl.add_css_class("qs-subtitle")
        vis_card.append(vis_lbl)

        self.status_lbl = Gtk.Label(label=self._vis_label(self.payload.get("visibility", "everyone")), xalign=0)
        self.status_lbl.add_css_class("qs-heading")
        vis_card.append(self.status_lbl)

        self.device_lbl = Gtk.Label(
            label=f"Visible as {self.payload.get('device_name', 'PC')} • ID {self.payload.get('endpoint_id', '')}",
            xalign=0,
        )
        self.device_lbl.add_css_class("qs-subtitle")
        vis_card.append(self.device_lbl)

        change_btn = Gtk.Button(label="Change visibility")
        change_btn.add_css_class("qs-secondary-btn")
        change_btn.connect("clicked", lambda *_: self.stack.set_visible_child_name("settings"))
        vis_card.append(change_btn)
        left.append(vis_card)

        # Quick Received Files Card (clean summary; full history is on its own page)
        recv_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        recv_card.add_css_class("qs-card")
        recv_title = Gtk.Label(label="Received files", xalign=0)
        recv_title.add_css_class("qs-heading")
        recv_card.append(recv_title)

        recent = self.payload.get("recent_files", [])
        count_text = (
            f"{len(recent)} file{'s' if len(recent) != 1 else ''} in Downloads/Quick Share"
            if recent
            else "Saved to Downloads/Quick Share"
        )
        recv_sub = Gtk.Label(label=count_text, xalign=0)
        recv_sub.add_css_class("qs-subtitle")
        recv_card.append(recv_sub)

        open_btn = Gtk.Button(label="Open Folder")
        open_btn.add_css_class("qs-secondary-btn")
        dl_dir = self.payload.get("download_dir", "")
        open_btn.connect("clicked", lambda *_: subprocess.Popen(["xdg-open", dl_dir]))
        recv_card.append(open_btn)
        left.append(recv_card)

        main_box.append(left)

        # Right Column: Drag & Drop Zone + Select Files button
        drop_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        drop_box.add_css_class("qs-dropzone")
        drop_box.set_hexpand(True)
        drop_box.set_vexpand(True)
        drop_box.set_valign(Gtk.Align.FILL)

        center = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        center.set_valign(Gtk.Align.CENTER)
        center.set_vexpand(True)

        drop_icon = Gtk.Image.new_from_icon_name("document-send-symbolic")
        drop_icon.set_pixel_size(52)
        center.append(drop_icon)

        drop_title = Gtk.Label(label="Drop files or folders to send")
        drop_title.add_css_class("qs-heading")
        center.append(drop_title)

        or_lbl = Gtk.Label(label="Share photos, videos, or documents with nearby devices")
        or_lbl.add_css_class("qs-subtitle")
        center.append(or_lbl)

        select_btn = Gtk.Button(label="Select files")
        select_btn.add_css_class("qs-primary-btn")
        select_btn.set_halign(Gtk.Align.CENTER)
        select_btn.connect("clicked", self._on_select_files)
        center.append(select_btn)

        drop_box.append(center)

        # GTK4 Drag & Drop Target (Gdk.FileList)
        drop_target = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
        drop_target.connect("enter", lambda *_: (drop_box.add_css_class("qs-dropzone-active"), Gdk.DragAction.COPY)[1])
        drop_target.connect("leave", lambda *_: drop_box.remove_css_class("qs-dropzone-active"))
        drop_target.connect("drop", self._on_drop_files, drop_box)
        drop_box.add_controller(drop_target)

        main_box.append(drop_box)
        return main_box

    def _build_history_page(self):
        scroll = Gtk.ScrolledWindow()
        scroll.set_vexpand(True)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        box.set_margin_top(6)
        box.set_margin_bottom(22)
        box.set_margin_start(22)
        box.set_margin_end(22)

        h_header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        back_btn = Gtk.Button()
        back_btn.set_icon_name("go-previous-symbolic")
        back_btn.add_css_class("qs-icon-btn")
        back_btn.connect("clicked", lambda *_: self.stack.set_visible_child_name("main"))
        h_title = Gtk.Label(label="Received Files", xalign=0, hexpand=True)
        h_title.add_css_class("qs-title")
        dl_dir = self.payload.get("download_dir", "")
        folder_btn = Gtk.Button(label="Open Folder")
        folder_btn.add_css_class("qs-secondary-btn")
        folder_btn.connect("clicked", lambda *_: subprocess.Popen(["xdg-open", dl_dir]))
        h_header.append(back_btn)
        h_header.append(h_title)
        h_header.append(folder_btn)
        box.append(h_header)

        recent = self.payload.get("recent_files", [])

        # Filter chips: All | Images | PDFs & Docs | Other
        filter_bar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        chip_buttons = {}

        def render_files(cat):
            for key, btn in chip_buttons.items():
                btn.remove_css_class("qs-chip-active")
                btn.remove_css_class("qs-chip")
                btn.add_css_class("qs-chip-active" if key == cat else "qs-chip")
            while True:
                child = list_box.get_first_child()
                if child is None:
                    break
                list_box.remove(child)

            filtered = [rf for rf in recent if cat == "all" or _file_category(rf.get("name", "")) == cat]
            if not filtered:
                empty_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
                empty_card.add_css_class("qs-card")
                empty_lbl = Gtk.Label(
                    label="No received files yet" if not recent else "No matching files",
                    xalign=0.5,
                )
                empty_lbl.add_css_class("qs-heading")
                empty_sub = Gtk.Label(label=f"Files shared with this device are saved to {dl_dir}", xalign=0.5)
                empty_sub.add_css_class("qs-subtitle")
                empty_card.append(empty_lbl)
                empty_card.append(empty_sub)
                list_box.append(empty_card)
                return

            for rf in filtered:
                row_card = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
                row_card.add_css_class("qs-card")

                fpath = rf.get("path", "")
                row_card.append(_build_file_preview(rf.get("name", ""), fpath))

                info = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
                info.set_hexpand(True)
                info.set_valign(Gtk.Align.CENTER)
                fname = Gtk.Label(label=rf.get("name", ""), xalign=0)
                fname.add_css_class("qs-heading")
                fname.set_ellipsize(2)  # MIDDLE

                ts = rf.get("modified", 0)
                when = datetime.fromtimestamp(ts).strftime("%b %d, %H:%M") if ts else ""
                meta_txt = format_bytes(rf.get("size", 0))
                if when:
                    meta_txt = f"{meta_txt} • {when}"
                fmeta = Gtk.Label(label=meta_txt, xalign=0)
                fmeta.add_css_class("qs-subtitle")
                info.append(fname)
                info.append(fmeta)
                row_card.append(info)

                if fpath:
                    open_file_btn = Gtk.Button(label="Open")
                    open_file_btn.add_css_class("qs-secondary-btn")
                    open_file_btn.set_valign(Gtk.Align.CENTER)
                    open_file_btn.connect("clicked", lambda _b, p=fpath: subprocess.Popen(["xdg-open", p]))
                    row_card.append(open_file_btn)

                list_box.append(row_card)

        for key, label in [("all", "All"), ("images", "Images"), ("docs", "PDFs & Docs"), ("other", "Other")]:
            cbtn = Gtk.Button(label=label)
            cbtn.add_css_class("qs-chip-active" if key == "all" else "qs-chip")
            cbtn.connect("clicked", lambda _b, k=key: render_files(k))
            chip_buttons[key] = cbtn
            filter_bar.append(cbtn)

        box.append(filter_bar)
        box.append(list_box)
        render_files("all")

        scroll.set_child(box)
        return scroll

    def _build_send_page(self):
        scroll = Gtk.ScrolledWindow()
        scroll.set_vexpand(True)

        self.send_page_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        self.send_page_box.set_margin_top(6)
        self.send_page_box.set_margin_bottom(22)
        self.send_page_box.set_margin_start(22)
        self.send_page_box.set_margin_end(22)
        scroll.set_child(self.send_page_box)
        self._refresh_send_page()
        return scroll

    def _refresh_send_page(self):
        if self.send_page_box is None:
            return
        while True:
            child = self.send_page_box.get_first_child()
            if child is None:
                break
            self.send_page_box.remove(child)

        # Header: Back | Send Files | Add files
        s_header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        back_btn = Gtk.Button()
        back_btn.set_icon_name("go-previous-symbolic")
        back_btn.add_css_class("qs-icon-btn")
        back_btn.connect("clicked", lambda *_: self.stack.set_visible_child_name("main"))
        s_title = Gtk.Label(label="Send Files", xalign=0, hexpand=True)
        s_title.add_css_class("qs-title")
        add_btn = Gtk.Button(label="Add files")
        add_btn.add_css_class("qs-secondary-btn")
        add_btn.connect("clicked", self._on_select_files)
        s_header.append(back_btn)
        s_header.append(s_title)
        s_header.append(add_btn)
        self.send_page_box.append(s_header)

        if self.send_result is not None:
            res_ok, res_msg = self.send_result
            res_card = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
            res_card.add_css_class("qs-card")
            r_badge = Gtk.Label(label="Sent" if res_ok else "Failed")
            r_badge.add_css_class("qs-badge-ok" if res_ok else "qs-badge-warn")
            r_badge.set_valign(Gtk.Align.CENTER)
            r_lbl = Gtk.Label(label=res_msg, xalign=0, hexpand=True)
            r_lbl.set_wrap(True)
            res_card.append(r_badge)
            res_card.append(r_lbl)
            self.send_page_box.append(res_card)

        # Selected Files Card (with thumbnail/badge, filename, size, and remove button)
        files_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        files_card.add_css_class("qs-card")
        total_size = sum(os.path.getsize(p) for p in self.selected_files if os.path.exists(p))
        noun = "file" if len(self.selected_files) == 1 else "files"
        fheader = Gtk.Label(
            label=f"Selected {noun} ({len(self.selected_files)}) • {format_bytes(total_size)}",
            xalign=0,
        )
        fheader.add_css_class("qs-heading")
        files_card.append(fheader)

        for fpath in self.selected_files:
            fname_str = os.path.basename(fpath)
            fsize = os.path.getsize(fpath) if os.path.exists(fpath) else 0
            frow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
            frow.append(_build_file_preview(fname_str, fpath))

            finfo = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            finfo.set_hexpand(True)
            finfo.set_valign(Gtk.Align.CENTER)
            nlbl = Gtk.Label(label=fname_str, xalign=0)
            nlbl.add_css_class("qs-heading")
            nlbl.set_ellipsize(2)  # MIDDLE
            slbl = Gtk.Label(label=format_bytes(fsize), xalign=0)
            slbl.add_css_class("qs-subtitle")
            finfo.append(nlbl)
            finfo.append(slbl)
            frow.append(finfo)

            rm_btn = Gtk.Button()
            rm_btn.set_icon_name("window-close-symbolic")
            rm_btn.add_css_class("qs-icon-btn")
            rm_btn.set_valign(Gtk.Align.CENTER)
            rm_btn.set_tooltip_text("Remove file")
            rm_btn.connect("clicked", self._on_remove_selected_file, fpath)
            frow.append(rm_btn)
            files_card.append(frow)

        self.send_page_box.append(files_card)

        # Nearby Devices Card
        dev_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        dev_card.add_css_class("qs-card")
        dev_head = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        dtitle = Gtk.Label(label="Nearby devices", xalign=0, hexpand=True)
        dtitle.add_css_class("qs-heading")
        dev_head.append(dtitle)
        if self.scanning or self.sending:
            sp = Gtk.Spinner()
            sp.start()
            dev_head.append(sp)
        dev_card.append(dev_head)

        if self.sending and self.selected_peer:
            sl = Gtk.Label(
                label=f"Sending {len(self.selected_files)} {noun} to {self.selected_peer['name']}...",
                xalign=0,
            )
            sl.add_css_class("qs-subtitle")
            dev_card.append(sl)
        elif self.scanning:
            sl = Gtk.Label(label="Scanning Wi-Fi & Bluetooth for nearby Quick Share devices...", xalign=0)
            sl.add_css_class("qs-subtitle")
            dev_card.append(sl)
        elif not self.discovered_peers:
            empty = Gtk.Label(
                label="No reachable devices found yet. Make sure Quick Share is open on your phone on the same Wi-Fi network.",
                xalign=0,
            )
            empty.set_wrap(True)
            empty.add_css_class("qs-subtitle")
            dev_card.append(empty)
        else:
            first_btn = None
            for p in self.discovered_peers:
                prow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
                rbtn = Gtk.CheckButton(group=first_btn)
                if first_btn is None:
                    first_btn = rbtn
                is_sel = (
                    self.selected_peer is not None
                    and self.selected_peer.get("key") == p.get("key")
                )
                if is_sel or (self.selected_peer is None and rbtn is first_btn):
                    rbtn.set_active(True)
                    self.selected_peer = p
                rbtn.connect("toggled", self._on_pick_peer, p)
                plbl = Gtk.Label(label=p["name"], xalign=0, hexpand=True)
                pbadge = Gtk.Label(label=p["transport"])
                pbadge.add_css_class("qs-badge-opt")
                prow.append(rbtn)
                prow.append(plbl)
                prow.append(pbadge)
                dev_card.append(prow)

            if all(p.get("transport") != "Wi-Fi" for p in self.discovered_peers):
                hint = Gtk.Label(
                    label="Tip: Connect both devices to the same Wi-Fi (or toggle Quick Share Hotspot) for high-speed transfer.",
                    xalign=0,
                )
                hint.set_wrap(True)
                hint.add_css_class("qs-subtitle")
                dev_card.append(hint)

        self.send_page_box.append(dev_card)

        if self.hotspot_info:
            hs_card = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
            hs_card.add_css_class("qs-card")
            hs_lbl = Gtk.Label(
                label=f"Hotspot Active • SSID: {self.hotspot_info['ssid']}  •  Password: {self.hotspot_info['password']}",
                xalign=0,
                hexpand=True,
            )
            hs_lbl.set_selectable(True)
            hs_lbl.set_wrap(True)
            hs_stop = Gtk.Button(label="Stop Hotspot")
            hs_stop.add_css_class("qs-secondary-btn")
            hs_stop.connect("clicked", lambda *_: self._toggle_hotspot())
            hs_card.append(hs_lbl)
            hs_card.append(hs_stop)
            self.send_page_box.append(hs_card)

        # Bottom Actions
        actions = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        actions.set_halign(Gtk.Align.END)

        hs_btn = Gtk.Button(label="Stop Hotspot" if self.hotspot_info else "Start Hotspot")
        hs_btn.add_css_class("qs-secondary-btn")
        hs_btn.set_sensitive(not self.sending)
        hs_btn.connect("clicked", lambda *_: self._toggle_hotspot())
        actions.append(hs_btn)

        cancel_btn = Gtk.Button(label="Cancel")
        cancel_btn.add_css_class("qs-secondary-btn")
        cancel_btn.set_sensitive(not self.sending)
        cancel_btn.connect("clicked", lambda *_: self.stack.set_visible_child_name("main"))

        rescan_btn = Gtk.Button(label="Scan Again")
        rescan_btn.add_css_class("qs-secondary-btn")
        rescan_btn.set_sensitive(not self.scanning and not self.sending)
        rescan_btn.connect("clicked", lambda *_: self._start_scan())

        send_btn = Gtk.Button(label="Sending..." if self.sending else "Send")
        send_btn.add_css_class("qs-primary-btn")
        send_btn.set_sensitive(
            bool(self.selected_files)
            and self.selected_peer is not None
            and not self.scanning
            and not self.sending
        )
        send_btn.connect("clicked", self._on_send_clicked)

        actions.append(cancel_btn)
        actions.append(rescan_btn)
        actions.append(send_btn)
        self.send_page_box.append(actions)

    def _on_remove_selected_file(self, _btn, path):
        self.selected_files = [p for p in self.selected_files if p != path]
        if not self.selected_files:
            self.stack.set_visible_child_name("main")
        else:
            self._refresh_send_page()

    def _toggle_hotspot(self):
        if not self.exe_path:
            return
        action = "stop" if self.hotspot_info else "start"
        self._toast("Stopping Quick Share Hotspot..." if action == "stop" else "Starting Quick Share Wi-Fi Hotspot...")

        def worker():
            res = subprocess.run(
                [self.exe_path, "hotspot", action],
                capture_output=True,
                text=True,
                check=False,
            )
            info_obj = None
            if action == "start" and res.returncode == 0:
                for line in reversed(res.stdout.strip().splitlines()):
                    if line.strip().startswith("{"):
                        try:
                            info_obj = json.loads(line.strip())
                            break
                        except Exception:
                            pass
            GLib.idle_add(self._finish_hotspot, action, res.returncode == 0, info_obj, res.stderr.strip())

        threading.Thread(target=worker, daemon=True).start()

    def _finish_hotspot(self, action, ok, info_obj, err_text):
        if action == "stop":
            self.hotspot_info = None
            self._toast("Hotspot stopped")
        elif ok and info_obj:
            self.hotspot_info = info_obj
            self._toast(f"Hotspot ready: {info_obj.get('ssid')}")
        else:
            msg = err_text.splitlines()[-1] if err_text else "Hotspot failed"
            self._toast(f"Hotspot failed: {msg}")
        self._refresh_send_page()
        return False

    def _on_pick_peer(self, btn, peer):
        if btn.get_active():
            self.selected_peer = peer

    def _start_scan(self):
        if not self.exe_path or self.scanning:
            return
        self.scanning = True
        self.discovered_peers = []
        self.selected_peer = None
        self._refresh_send_page()

        def worker():
            peers = []
            try:
                out = subprocess.run(
                    [self.exe_path, "discover", "--json"],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                if out.returncode == 0 and out.stdout.strip():
                    for line in reversed(out.stdout.strip().splitlines()):
                        line = line.strip()
                        if line.startswith("{"):
                            peers = json.loads(line).get("peers", [])
                            break
            except Exception:
                peers = []
            GLib.idle_add(self._finish_scan, peers)

        threading.Thread(target=worker, daemon=True).start()

    def _finish_scan(self, peers):
        self.scanning = False
        peers.sort(
            key=lambda p: (0 if p.get("transport") in ("Wi-Fi", "AirDrop") else 1, p.get("name", ""))
        )
        self.discovered_peers = peers
        self.selected_peer = peers[0] if peers else None
        self._refresh_send_page()
        return False

    def _on_send_clicked(self, *_):
        if not self.exe_path or not self.selected_peer or not self.selected_files:
            return
        peer = self.selected_peer
        self.sending = True
        self.send_result = None
        self._refresh_send_page()
        files = list(self.selected_files)

        if peer.get("transport") in ("Wi-Fi", "AirDrop"):
            cmd = [self.exe_path, "send", "--to", peer["id"], *files]
        else:
            cmd = [self.exe_path, "send", "--bt", peer["id"], *files]

        def worker():
            res = subprocess.run(
                cmd,
                capture_output=True,
                text=True,
                check=False,
            )
            GLib.idle_add(self._finish_send, res.returncode == 0, peer["name"], res.stderr.strip(), len(files))

        threading.Thread(target=worker, daemon=True).start()

    def _finish_send(self, ok, peer_name, err_text, count):
        self.sending = False
        noun = "file" if count == 1 else "files"
        if ok:
            msg = f"Sent {count} {noun} successfully to {peer_name}"
            self.send_result = (True, msg)
            self._toast(msg)
        else:
            msg = err_text.splitlines()[-1] if err_text else "Transfer failed"
            self.send_result = (False, f"Send failed: {msg}")
            self._toast(f"Send failed: {msg}")
        self._refresh_send_page()
        return False

    def _build_settings_page(self):
        scroll = Gtk.ScrolledWindow()
        scroll.set_vexpand(True)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        box.set_margin_top(6)
        box.set_margin_bottom(22)
        box.set_margin_start(22)
        box.set_margin_end(22)

        # Settings header with Back button
        s_header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        back_btn = Gtk.Button()
        back_btn.set_icon_name("go-previous-symbolic")
        back_btn.add_css_class("qs-icon-btn")
        back_btn.connect("clicked", lambda *_: self.stack.set_visible_child_name("main"))
        s_title = Gtk.Label(label="Settings", xalign=0)
        s_title.add_css_class("qs-title")
        s_header.append(back_btn)
        s_header.append(s_title)
        box.append(s_header)

        # Google Account Card
        acct = self.payload.get("google_email")
        has_cid = self.payload.get("has_client_id", False)
        acct_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        acct_card.add_css_class("qs-card")
        acct_top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        acct_info = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        acct_info.set_hexpand(True)
        acct_title = Gtk.Label(
            label=acct if acct else "Google Account",
            xalign=0,
        )
        acct_title.add_css_class("qs-heading")
        acct_sub = Gtk.Label(
            label="Signed in • Contacts visibility enabled"
            if acct
            else "Not signed in • Sign in to enable Contacts visibility",
            xalign=0,
        )
        acct_sub.add_css_class("qs-subtitle")
        acct_info.append(acct_title)
        acct_info.append(acct_sub)
        acct_top.append(acct_info)
        acct_action = Gtk.Button(label="Sign out" if acct else "Sign in")
        acct_action.add_css_class("qs-secondary-btn" if acct else "qs-primary-btn")
        acct_action.set_valign(Gtk.Align.CENTER)
        acct_top.append(acct_action)
        acct_card.append(acct_top)

        cid_entry = None
        if not acct and not has_cid:
            cid_entry = Gtk.Entry()
            cid_entry.add_css_class("qs-entry")
            cid_entry.set_placeholder_text("Google OAuth Client ID (for Contacts visibility)")
            acct_card.append(cid_entry)

        if acct:
            def on_logout(*_):
                if self.exe_path:
                    subprocess.Popen([self.exe_path, "logout"])
                    self._toast("Signed out of Google account")
            acct_action.connect("clicked", on_logout)
        else:
            def on_login(*_):
                if not self.exe_path:
                    return
                cid = cid_entry.get_text().strip() if cid_entry is not None else ""
                if not has_cid and not cid:
                    self._toast("Enter a Google OAuth Client ID first")
                    return
                cmd = [self.exe_path, "login"]
                if cid:
                    cmd.extend(["--client-id", cid])
                subprocess.Popen(cmd)
                self._toast("Opening Google Sign-In in browser...")
            acct_action.connect("clicked", on_login)
        box.append(acct_card)

        # Device Name Card
        name_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        name_card.add_css_class("qs-card")
        name_title = Gtk.Label(label="Device name (visible to others as)", xalign=0)
        name_title.add_css_class("qs-heading")
        name_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        name_entry = Gtk.Entry()
        name_entry.add_css_class("qs-entry")
        name_entry.set_hexpand(True)
        name_entry.set_text(self.payload.get("device_name", ""))
        save_name_btn = Gtk.Button(label="Save")
        save_name_btn.add_css_class("qs-primary-btn")

        def on_save_name(*_):
            new_name = name_entry.get_text().strip()
            if new_name and self.exe_path:
                subprocess.Popen([self.exe_path, "rename", new_name])
                self.device_lbl.set_text(
                    f"Visible as {new_name} • ID {self.payload.get('endpoint_id', '')}"
                )
                self._toast(f"Device name updated to {new_name}")

        name_entry.connect("activate", on_save_name)
        save_name_btn.connect("clicked", on_save_name)
        name_row.append(name_entry)
        name_row.append(save_name_btn)
        name_card.append(name_title)
        name_card.append(name_row)
        box.append(name_card)

        # Visibility Card
        vis_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        vis_card.add_css_class("qs-card")
        vis_title = Gtk.Label(label="Who can share with you", xalign=0)
        vis_title.add_css_class("qs-heading")
        vis_card.append(vis_title)

        acct = self.payload.get("google_email")
        current_vis = self.payload.get("visibility", "everyone")
        modes = [
            ("everyone", "Everyone", "Anyone nearby can share with you"),
            ("everyone10m", "Everyone for 10 minutes", "Temporarily visible, then reverts"),
            ("contacts", "Contacts only", "Requires Google account sign-in"),
            ("hidden", "Hidden", "No one can see this device"),
        ]
        first_btn = None
        for key, label, desc in modes:
            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
            btn = Gtk.CheckButton(group=first_btn)
            if first_btn is None:
                first_btn = btn
            btn.set_active(
                current_vis == key
                or (current_vis == "everyone_for10_minutes" and key == "everyone10m")
            )
            if key == "contacts" and not acct:
                btn.set_sensitive(False)
            btn.connect("toggled", self._on_vis_toggled, key)
            tbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
            lbl = Gtk.Label(label=label, xalign=0)
            dlbl = Gtk.Label(label=desc, xalign=0)
            dlbl.add_css_class("qs-subtitle")
            tbox.append(lbl)
            tbox.append(dlbl)
            row.append(btn)
            row.append(tbox)
            vis_card.append(row)
        box.append(vis_card)

        # System & Radio Status Card
        health_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        health_card.add_css_class("qs-card")
        htitle = Gtk.Label(label="System & Radio Status", xalign=0)
        htitle.add_css_class("qs-heading")
        health_card.append(htitle)
        for item in self.payload.get("health", []):
            hrow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            name_lbl = Gtk.Label(label=item["name"], xalign=0, hexpand=True)
            req_lbl = Gtk.Label(label=item["priority"])
            req_lbl.add_css_class("qs-badge-opt")
            status_lbl = Gtk.Label(label="Ready" if item["ok"] else "Unavailable")
            status_lbl.add_css_class("qs-badge-ok" if item["ok"] else "qs-badge-warn")
            hrow.append(name_lbl)
            hrow.append(req_lbl)
            hrow.append(status_lbl)
            health_card.append(hrow)
        box.append(health_card)

        scroll.set_child(box)
        return scroll

    def _vis_label(self, vis_key):
        return {
            "everyone": "Visible to Everyone",
            "everyone10m": "Visible for 10 min",
            "everyone_for10_minutes": "Visible for 10 min",
            "contacts": "Contacts only",
            "hidden": "Hidden",
        }.get(vis_key, "Visible to Everyone")

    def _on_vis_toggled(self, btn, key):
        if btn.get_active() and self.exe_path:
            label = self._vis_label(key)
            self.status_lbl.set_text(label)
            self._toast(f"Visibility set to {label}")
            threading.Thread(
                target=lambda: subprocess.run([self.exe_path, "visibility", key], check=False),
                daemon=True,
            ).start()

    def _on_select_files(self, *_):
        dialog = Gtk.FileDialog()
        dialog.set_title("Select files to share")
        dialog.open_multiple(self.win, None, self._on_files_picked)

    def _on_files_picked(self, dialog, result):
        try:
            files = dialog.open_multiple_finish(result)
        except Exception:
            return
        paths = []
        for i in range(files.get_n_items()):
            f = files.get_item(i)
            p = f.get_path()
            if p:
                paths.append(p)
        self._launch_send(paths)

    def _on_drop_files(self, _target, value, _x, _y, drop_box):
        drop_box.remove_css_class("qs-dropzone-active")
        paths = []
        if isinstance(value, Gdk.FileList):
            for f in value.get_files():
                p = f.get_path()
                if p:
                    paths.append(p)
        if paths:
            self._launch_send(paths)
            return True
        return False

    def _launch_send(self, paths):
        expanded = []
        for p in paths:
            if os.path.isfile(p):
                expanded.append(p)
            elif os.path.isdir(p):
                for root_dir, _dirs, files in os.walk(p):
                    for fn in sorted(files):
                        expanded.append(os.path.join(root_dir, fn))
        for p in expanded:
            if p not in self.selected_files:
                self.selected_files.append(p)
        if not self.selected_files:
            self._toast("No files found in selection")
            return
        self.send_result = None
        self._refresh_send_page()
        self.stack.set_visible_child_name("send")
        if not self.discovered_peers and not self.scanning:
            self._start_scan()


def format_bytes(size):
    for unit in ("B", "KB", "MB", "GB"):
        if size < 1024.0 or unit == "GB":
            return f"{size:.1f} {unit}" if unit != "B" else f"{int(size)} B"
        size /= 1024.0


def _file_category(filename):
    ext = os.path.splitext(filename)[1].lower()
    if ext in (".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".heic", ".svg"):
        return "images"
    if ext in (".pdf", ".doc", ".docx", ".txt", ".md", ".rtf", ".odt", ".xlsx", ".csv", ".pptx"):
        return "docs"
    return "other"


def _build_file_preview(filename, path):
    ext = os.path.splitext(filename)[1].lower()
    if ext in (".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp") and path and os.path.exists(path):
        try:
            pic = Gtk.Picture.new_for_filename(path)
            pic.set_size_request(48, 48)
            pic.set_can_shrink(True)
            pic.set_content_fit(Gtk.ContentFit.COVER)
            pic.add_css_class("qs-thumb")
            return pic
        except Exception:
            pass

    if ext == ".pdf":
        text, cls = "PDF", "qs-type-pdf"
    elif ext in (".doc", ".docx", ".txt", ".md", ".rtf", ".odt", ".xlsx", ".csv", ".pptx"):
        text, cls = ext.lstrip(".").upper()[:4] or "DOC", "qs-type-doc"
    elif ext in (".mp4", ".mkv", ".mov", ".webm", ".avi"):
        text, cls = "VID", "qs-type-video"
    elif ext in (".mp3", ".flac", ".wav", ".ogg", ".m4a"):
        text, cls = "AUD", "qs-type-audio"
    elif ext in (".zip", ".tar", ".gz", ".7z", ".rar"):
        text, cls = "ZIP", "qs-type-archive"
    else:
        text, cls = (ext.lstrip(".").upper()[:4] or "FILE"), "qs-type-other"

    badge = Gtk.Label(label=text)
    badge.set_halign(Gtk.Align.CENTER)
    badge.set_valign(Gtk.Align.CENTER)
    badge.add_css_class("qs-file-pill")
    badge.add_css_class(cls)
    return badge


def main():
    GLib.set_prgname("org.quickshare.dashboard")
    GLib.set_application_name("Quick Share")
    Gtk.Window.set_default_icon_name("org.quickshare.dashboard")

    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["prompt", "dashboard", "send"])
    parser.add_argument("--payload", required=True)
    parser.add_argument("--exe", default="")
    args = parser.parse_args()
    data = json.loads(args.payload)

    if args.mode == "prompt":
        app = AcceptPromptApp(data)
        app.run(None)
        sys.exit(0 if app.accepted else 1)
    elif args.mode == "send":
        app = SendSheetApp(data)
        app.run(None)
        if app.exit_code == 0 and app.selected_key:
            print(app.selected_key, flush=True)
        sys.exit(app.exit_code)
    else:
        app = DashboardApp(data, args.exe)
        app.run(None)


if __name__ == "__main__":
    main()
