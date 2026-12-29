// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Coolbuster10. Part of the Ayuz fork, added 2026-12-29.

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {Controls} from './controls.js';
import {Dimming} from './dimming.js';
import {TargetMode} from './targetMode.js';
import {AutoHide, Transparency} from './topBar.js';
import {PixelRefresh} from './pixelRefresh.js';

// Each feature is created when it is turned on. Its destroy() puts everything
// back that its constructor changed, so an idle extension changes nothing.
export default class AyuzOledExtension extends Extension {
    enable() {
        this._settings = this.getSettings();
        const minutes = () => this._settings.get_int('pixel-refresh-minutes');
        this._features = [
            // For the touchpad gestures. Only answers calls.
            {wanted: () => true, create: () => new Controls()},
            // Only the dimming stays on the lock screen, which would otherwise flash.
            {
                wanted: () => this._settings.get_int('dimming') < 100,
                create: () => new Dimming(this._settings),
            },
            {
                wanted: () => this._unlocked() && this._settings.get_boolean('target-mode'),
                create: () => new TargetMode(),
            },
            {
                wanted: () => this._unlocked() && this._settings.get_boolean('autohide-top-bar') &&
                    AutoHide.isPossible(),
                create: () => new AutoHide(),
            },
            {
                wanted: () => this._unlocked() && this._settings.get_boolean('transparent-top-bar'),
                create: () => new Transparency(),
            },
            {
                wanted: () => this._unlocked() && this._settings.get_boolean('pixel-refresh'),
                create: () => new PixelRefresh(minutes()),
                version: minutes,
            },
        ];
        this._settings.connectObject('changed', () => this._sync(), this);
        Main.sessionMode.connectObject('updated', () => this._sync(), this);

        // While the shell starts, it animates the top bar itself.
        if (Main.layoutManager._startingUp)
            Main.layoutManager.connectObject('startup-complete', () => this._sync(), this);
        else
            this._sync();
    }

    disable() {
        this._settings.disconnectObject(this);
        Main.sessionMode.disconnectObject(this);
        Main.layoutManager.disconnectObject(this);
        for (const feature of this._features)
            this._stop(feature);
        this._features = null;
        this._settings = null;
    }

    _unlocked() {
        return Main.sessionMode.currentMode === 'user';
    }

    _sync() {
        for (const feature of this._features) {
            const wanted = feature.wanted();
            const version = feature.version?.();
            if (feature.running && (!wanted || version !== feature.runningVersion))
                this._stop(feature);
            if (wanted && !feature.running) {
                try {
                    feature.running = feature.create();
                    feature.runningVersion = version;
                } catch (e) {
                    // One broken feature must not take the others along.
                    logError(e, this.uuid);
                }
            }
        }
    }

    _stop(feature) {
        try {
            feature.running?.destroy();
        } catch (e) {
            logError(e, this.uuid);
        }
        feature.running = null;
    }
}
