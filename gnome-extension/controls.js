// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Coolbuster10. Part of the Ayuz fork, added 2026-12-29.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as Volume from 'resource:///org/gnome/shell/ui/status/volume.js';

const PATH = '/io/github/coolbuster10/ayuz/Controls';
const INTERFACE = `
<node>
  <interface name="io.github.coolbuster10.ayuz.Controls">
    <method name="AdjustVolume"><arg type="d" direction="in"/></method>
    <method name="AdjustBrightness"><arg type="d" direction="in"/></method>
    <method name="ShowSeek">
      <arg type="b" name="forward" direction="in"/>
      <arg type="s" name="label" direction="in"/>
      <arg type="d" name="level" direction="in"/>
    </method>
    <method name="PressArrows">
      <arg type="i" name="count" direction="in"/>
      <arg type="s" name="title" direction="in"/>
      <arg type="b" name="allowed" direction="out"/>
    </method>
    <method name="PressSpace">
      <arg type="s" name="title" direction="in"/>
      <arg type="b" name="allowed" direction="out"/>
    </method>
    <method name="CanPressKeys">
      <arg type="s" name="title" direction="in"/>
      <arg type="b" name="allowed" direction="out"/>
      <arg type="s" name="app" direction="out"/>
    </method>
  </interface>
</node>`;
const PRESS_EVERY_MS = 60;
const MOST_PRESSES = 120;

/** What the touchpad gestures of the app need from the shell. Does nothing until it is called. */
export class Controls {
    constructor() {
        this._presses = 0;
        this._pressing = 0;
        this._keyboard = null;
        this._object = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this);
        this._object.export(Gio.DBus.session, PATH);
    }

    /** `change` is a part of the full range, such as 0.01. */
    AdjustVolume(change) {
        const control = Volume.getMixerControl();
        const stream = control.get_default_sink();
        if (!stream || !Number.isFinite(change))
            return;
        const output = Main.panel.statusArea.quickSettings?._volumeOutput?._output;
        const full = control.get_vol_max_norm();
        const most = full * (output?.getMaxLevel() ?? 1);
        if (change > 0 && stream.is_muted)
            stream.change_is_muted(false);
        stream.volume = Math.max(0, Math.min(Math.max(most, stream.volume), stream.volume + change * full));
        stream.push_volume();
        output?.showOSD();
    }

    AdjustBrightness(change) {
        // Setting it shows the overlay, as for the keys.
        const scale = Main.brightnessManager.globalScale;
        if (scale && Number.isFinite(change))
            scale.value = Math.max(0, Math.min(1, scale.value + change));
    }

    /** A negative level: the length is unknown. */
    ShowSeek(forward, label, level) {
        if (Main.sessionMode.isLocked)
            return;
        const icon = Gio.Icon.new_for_string(
            forward ? 'media-seek-forward-symbolic' : 'media-seek-backward-symbolic');
        Main.osdWindowManager.showAll(icon, label.slice(0, 60), level >= 0 ? Math.min(level, 1) : null, 1);
    }

    CanPressKeys(title) {
        const app = Shell.WindowTracker.get_default().focus_app;
        return [this._canPressKeys(title), app?.get_id()?.replace(/\.desktop$/, '') ?? ''];
    }

    _canPressKeys(title) {
        const window = global.display.focus_window;
        // Somebody writes: a text field has the focus.
        if (!window || Main.actionMode !== Shell.ActionMode.NORMAL || Main.inputMethod.currentFocus)
            return false;
        const app = Shell.WindowTracker.get_default().get_window_app(window);
        const categories = app?.get_app_info()?.get_categories()?.split(';') ?? [];
        // In any other program, such as a browser, what plays must be what is in front.
        return categories.includes('Player') || (title.length > 3 && !!window.title?.includes(title));
    }

    PressSpace(title) {
        if (!this._canPressKeys(title))
            return false;
        this._press(Clutter.KEY_space);
        return true;
    }

    /** Presses left (negative) or right one by one, as long as the player stays in front. */
    PressArrows(count, title) {
        if (!this._canPressKeys(title))
            return false;
        this._presses = Math.max(-MOST_PRESSES, Math.min(MOST_PRESSES, this._presses + count));
        this._pressing ||= GLib.timeout_add(GLib.PRIORITY_DEFAULT, PRESS_EVERY_MS, () => {
            if (this._presses === 0 || !this._canPressKeys(title)) {
                this._presses = 0;
                this._pressing = 0;
                return GLib.SOURCE_REMOVE;
            }
            this._press(this._presses > 0 ? Clutter.KEY_Right : Clutter.KEY_Left);
            this._presses -= Math.sign(this._presses);
            return GLib.SOURCE_CONTINUE;
        });
        return true;
    }

    _press(key) {
        this._keyboard ??= global.stage.context.get_backend().get_default_seat()
            .create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
        const time = GLib.get_monotonic_time();
        this._keyboard.notify_keyval(time, key, Clutter.KeyState.PRESSED);
        this._keyboard.notify_keyval(time, key, Clutter.KeyState.RELEASED);
    }

    destroy() {
        if (this._pressing)
            GLib.source_remove(this._pressing);
        this._object.unexport();
        this._keyboard = null;
    }
}
