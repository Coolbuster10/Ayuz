// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Coolbuster10. Part of the Ayuz fork, added 2026-12-29.

import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const SLIDE_MS = 200;
const LOOK_MS = 300;

export class Transparency {
    constructor() {
        Main.panel.add_style_class_name('ayuz-transparent');
    }

    destroy() {
        Main.panel.remove_style_class_name('ayuz-transparent');
    }
}

/**
 * Slides the top bar out and gives its space to the windows. A barrier at the
 * top edge brings it back, so no window loses a pixel to it.
 */
export class AutoHide {
    /** Not when another extension has already taken the bar out of its place. */
    static isPossible() {
        const {panelBox, uiGroup} = Main.layoutManager;
        return panelBox.get_parent() === uiGroup;
    }

    constructor() {
        this._box = Main.layoutManager.panelBox;
        this._shown = true;
        this._look = 0;
        this._reserveSpace(false);

        this._box.connectObject('notify::height', () => this._place(), this);
        Main.layoutManager.connectObject('monitors-changed', () => this._moveBarrier(), this);
        Main.overview.connectObject(
            'showing', () => this._show(true),
            'hiding', () => this._watch(),
            this);
        // Shortcuts open these two without the mouse.
        for (const name of ['dateMenu', 'quickSettings']) {
            Main.panel.statusArea[name]?.menu.connectObject('open-state-changed', (_menu, open) => {
                if (open)
                    this._show(false);
            }, this);
        }
        this._moveBarrier();
        this._watch();
    }

    _reserveSpace(reserve) {
        if (!AutoHide.isPossible())
            return;
        Main.layoutManager.untrackChrome(this._box);
        Main.layoutManager.trackChrome(this._box, {affectsStruts: reserve, trackFullscreen: true});
    }

    _moveBarrier() {
        this._barrier?.destroy();
        this._barrier = null;
        const monitor = Main.layoutManager.primaryMonitor;
        if (!monitor)
            return;
        this._barrier = new Meta.Barrier({
            backend: global.backend,
            x1: monitor.x,
            x2: monitor.x + monitor.width,
            y1: monitor.y,
            y2: monitor.y,
            directions: Meta.BarrierDirection.POSITIVE_Y,
        });
        this._barrier.connect('hit', (barrier, event) => {
            // There may be another screen above.
            barrier.release(event);
            if (Main.actionMode === Shell.ActionMode.NORMAL && !Main.layoutManager.primaryMonitor.inFullscreen)
                this._show(true);
        });
    }

    _show(animate) {
        this._shown = true;
        this._slide(animate);
        this._watch();
    }

    // Only while the bar is visible: is it still needed?
    _watch() {
        this._look ||= GLib.timeout_add(GLib.PRIORITY_DEFAULT, LOOK_MS, () => {
            if (this._isNeeded())
                return GLib.SOURCE_CONTINUE;
            this._look = 0;
            this._shown = false;
            this._slide(true);
            return GLib.SOURCE_REMOVE;
        });
    }

    _isNeeded() {
        const [x, y] = global.get_pointer();
        const {x: left, y: top, width, height} = this._box;
        const focus = global.stage.key_focus;
        return Main.overview.visible || !!Main.panel.menuManager.activeMenu ||
            (x >= left && x < left + width && y >= top && y < top + height) ||
            (focus !== null && Main.panel.contains(focus));
    }

    _place() {
        this._box.remove_all_transitions();
        this._box.translation_y = this._shown ? 0 : -this._box.height;
    }

    _slide(animate) {
        if (Main.overview.visible)
            Main.panel.remove_style_class_name('ayuz-over-window');
        else
            Main.panel.add_style_class_name('ayuz-over-window');
        if (!animate) {
            this._place();
            return;
        }
        this._box.ease({
            translation_y: this._shown ? 0 : -this._box.height,
            duration: SLIDE_MS,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });
    }

    destroy() {
        if (this._look)
            GLib.source_remove(this._look);
        this._barrier?.destroy();
        this._box.disconnectObject(this);
        Main.layoutManager.disconnectObject(this);
        Main.overview.disconnectObject(this);
        for (const name of ['dateMenu', 'quickSettings'])
            Main.panel.statusArea[name]?.menu.disconnectObject(this);
        Main.panel.remove_style_class_name('ayuz-over-window');
        this._shown = true;
        this._place();
        this._reserveSpace(true);
    }
}
