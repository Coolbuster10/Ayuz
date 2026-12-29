// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Coolbuster10. Part of the Ayuz fork, added 2026-12-29.

import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {ScreenOnly} from './screenOnly.js';

const FADE_MS = 200;
// Also enforced by the settings schema. The screen must never turn black.
const DARKEST = 20;
const SHORTCUT = 'reset-dimming';

/**
 * Darkens the whole picture with a black layer above everything. GNOME's own
 * brightness only drives the backlight, which is what flickers on OLED.
 */
export class Dimming {
    constructor(settings) {
        this._settings = settings;
        this._black = new Clutter.Actor({
            background_color: new Cogl.Color({red: 0, green: 0, blue: 0, alpha: 255}),
            opacity: 0,
            x_expand: true,
            y_expand: true,
        });
        this._layer = new ScreenOnly({
            layout_manager: new Clutter.BinLayout(),
            constraints: new Clutter.BindConstraint({
                source: global.stage,
                coordinate: Clutter.BindCoordinate.ALL,
            }),
        });
        this._layer.add_child(this._black);
        global.stage.add_child(this._layer);
        // Otherwise a fullscreen window goes straight to the screen, past this layer.
        global.compositor.disable_unredirect();

        Main.wm.addKeybinding(SHORTCUT, settings, Meta.KeyBindingFlags.NONE,
            Shell.ActionMode.ALL, () => settings.reset('dimming'));
        settings.connectObject('changed::dimming', () => this._update(), this);
        this._update();
    }

    _update() {
        const percent = Math.max(DARKEST, Math.min(100, this._settings.get_int('dimming')));
        this._black.ease({
            opacity: Math.round(255 * (100 - percent) / 100),
            duration: FADE_MS,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });
    }

    destroy() {
        this._settings.disconnectObject(this);
        Main.wm.removeKeybinding(SHORTCUT);
        global.compositor.enable_unredirect();
        this._layer.destroy();
    }
}
