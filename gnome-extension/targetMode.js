// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Coolbuster10. Part of the Ayuz fork, added 2026-12-29.

import Clutter from 'gi://Clutter';
import Meta from 'gi://Meta';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {ScreenOnly} from './screenOnly.js';

const FADE_MS = 200;
const VEIL_OPACITY = 115;   // 45 %
// Menus, pop-ups, tooltips, docks and the desktop have other types.
const DIMMED_TYPES = [
    Meta.WindowType.NORMAL,
    Meta.WindowType.DIALOG,
    Meta.WindowType.MODAL_DIALOG,
    Meta.WindowType.UTILITY,
];

function root(window) {
    for (let parent; (parent = window.get_transient_for());)
        window = parent;
    return window;
}

/**
 * Puts a dark veil on every window but the focused one and its dialogs. A veil
 * is a child of its window, so it moves, scales and closes with it.
 */
export class TargetMode {
    constructor() {
        this._veils = new Map();
        this._focus = null;
        this._later = 0;

        global.display.connectObject(
            'notify::focus-window', () => this._sync(),
            'in-fullscreen-changed', () => this._sync(),
            'window-created', () => this._syncLater(),
            this);
        global.window_manager.connectObject(
            'minimize', () => this._syncLater(),
            'unminimize', () => this._syncLater(),
            this);
        Main.overview.connectObject(
            'showing', () => this._sync(),
            'hidden', () => this._sync(),
            this);
        this._sync();
    }

    // The actor of a new window is only there a moment after its signal.
    _syncLater() {
        this._later ||= global.compositor.get_laters().add(Meta.LaterType.BEFORE_REDRAW, () => {
            this._later = 0;
            this._sync();
            return false;
        });
    }

    _sync() {
        // The shell takes the focus for its menus: the last window stays bright then.
        const focus = global.display.focus_window;
        if (focus)
            this._focus = root(focus);
        const windows = global.get_window_actors();
        if (this._focus && !windows.some(a => a.meta_window === this._focus))
            this._focus = null;

        const paused = !this._focus || this._focus.minimized || Main.overview.visible ||
            Main.layoutManager.monitors.some(m => m.inFullscreen);

        for (const actor of windows) {
            const window = actor.meta_window;
            if (!window || !DIMMED_TYPES.includes(window.window_type))
                continue;
            const dim = !paused && root(window) !== this._focus;
            if (dim && !this._veils.has(actor))
                this._addVeil(actor);
            this._veils.get(actor)?.veil.ease({
                opacity: dim ? VEIL_OPACITY : 0,
                duration: FADE_MS,
                mode: Clutter.AnimationMode.EASE_OUT_QUAD,
                onComplete: () => {
                    if (!dim)
                        this._removeVeil(actor);
                },
            });
        }
    }

    _addVeil(actor) {
        const window = actor.meta_window;
        const layer = new ScreenOnly();
        const veil = new St.Widget({style_class: 'ayuz-window-veil', opacity: 0});
        layer.add_child(veil);
        actor.add_child(layer);
        this._veils.set(actor, {layer, veil});

        const fit = () => {
            const frame = window.get_frame_rect();
            const buffer = window.get_buffer_rect();
            veil.set_position(frame.x - buffer.x, frame.y - buffer.y);
            veil.set_size(frame.width, frame.height);
            // Maximized and tiled windows have no round corners.
            if (window.maximized_horizontally || window.maximized_vertically)
                veil.add_style_class_name('square');
            else
                veil.remove_style_class_name('square');
        };
        window.connectObject('size-changed', fit, 'position-changed', fit, layer);
        actor.connectObject('destroy', () => this._veils.delete(actor), layer);
        fit();
    }

    _removeVeil(actor) {
        const {layer} = this._veils.get(actor) ?? {};
        if (!layer)
            return;
        this._veils.delete(actor);
        actor.meta_window?.disconnectObject(layer);
        actor.disconnectObject(layer);
        layer.destroy();
    }

    destroy() {
        if (this._later)
            global.compositor.get_laters().remove(this._later);
        global.display.disconnectObject(this);
        global.window_manager.disconnectObject(this);
        Main.overview.disconnectObject(this);
        for (const actor of [...this._veils.keys()])
            this._removeVeil(actor);
    }
}
