// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Coolbuster10. Part of the Ayuz fork, added 2026-12-29.

import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import GLib from 'gi://GLib';
import Gvc from 'gi://Gvc';
import Shell from 'gi://Shell';

import * as GnomeSession from 'resource:///org/gnome/shell/misc/gnomeSession.js';
import * as LoginManager from 'resource:///org/gnome/shell/misc/loginManager.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as Volume from 'resource:///org/gnome/shell/ui/status/volume.js';

const INHIBIT_IDLE = 8;
const RETRY_SECONDS = 30;
// 20 steps a second are smooth enough and save power on a 120 Hz screen.
const STEP_MS = 50;
const STEP_PX = 3;
const FADE_MS = 600;
// Each kind of subpixel is lit for a quarter of the time, and rests for the others.
const BANDS = [[200, 0, 0], [0, 200, 0], [0, 0, 200], [0, 0, 0]];

/**
 * Shows moving color bands when nobody uses the laptop. It takes no grab and no
 * inhibitor, so the lock screen, blanking and sleep work as without it.
 */
export class PixelRefresh {
    constructor(minutes) {
        this._idle = global.backend.get_core_idle_monitor();
        this._session = GnomeSession.SessionManager(() => {});
        this._camera = new Shell.CameraMonitor();
        this._recordings = new Set();
        this._retry = 0;
        this._activeWatch = 0;
        this._idleWatch = this._idle.add_idle_watch(minutes * 60 * 1000, () => this._tryStart());

        global.backend.get_remote_access_controller()?.connectObject('new-handle', (_c, handle) => {
            if (!handle.is_recording)
                return;
            this._recordings.add(handle);
            handle.connectObject('stopped', () => this._recordings.delete(handle), this);
            this._pause();
        }, this);
        const stop = () => this._stop();
        Main.screenShield?.connectObject('active-changed', stop, 'locked-changed', stop, this);
        LoginManager.getLoginManager().connectObject('prepare-for-sleep', stop, this);
        const pause = () => this._pause();
        Main.layoutManager.connectObject('monitors-changed', pause, this);
        global.display.connectObject('in-fullscreen-changed', pause, this);
    }

    /** Video, a call, a presentation or the lock screen. */
    _isBusy() {
        const recording = Volume.getMixerControl().get_sources()
            .some(source => source.state === Gvc.MixerStreamState.RUNNING);
        return recording || this._camera.cameras_in_use || this._recordings.size > 0 ||
            Main.layoutManager.monitors.some(m => m.inFullscreen) ||
            Main.screenShield?.active || Main.screenShield?.locked;
    }

    async _tryStart() {
        this._watchForUser();
        let inhibited = false;
        try {
            [inhibited] = await this._session.IsInhibitedAsync(INHIBIT_IDLE);
        } catch {
            // No session manager: nobody can have asked it.
        }
        // The user came back, or this was turned off, while waiting for the answer.
        if (!this._activeWatch || this._screen)
            return;
        if (!inhibited && !this._isBusy()) {
            this._start();
            return;
        }
        this._tryLater();
    }

    _tryLater() {
        this._retry ||= GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, RETRY_SECONDS, () => {
            this._retry = 0;
            this._tryStart();
            return GLib.SOURCE_REMOVE;
        });
    }

    _watchForUser() {
        this._activeWatch ||= this._idle.add_user_active_watch(() => {
            this._activeWatch = 0;
            this._stop();
        });
    }

    _start() {
        const {width, height} = global.stage;
        const band = Math.ceil(width / BANDS.length);
        // Reactive: the click that ends it does not reach the window below.
        this._screen = new Clutter.Actor({width, height, reactive: true, opacity: 0, clip_to_allocation: true});
        this._bands = new Clutter.Actor();
        for (let i = 0; i <= BANDS.length; i++) {
            const [red, green, blue] = BANDS[i % BANDS.length];
            this._bands.add_child(new Clutter.Actor({
                x: i * band,
                width: band,
                height,
                background_color: new Cogl.Color({red, green, blue, alpha: 255}),
            }));
        }
        this._screen.add_child(this._bands);
        Main.uiGroup.add_child(this._screen);
        this._screen.ease({opacity: 255, duration: FADE_MS, mode: Clutter.AnimationMode.LINEAR});

        this._cursor = global.backend.get_cursor_tracker();
        this._cursor.inhibit_cursor_visibility();
        this._step = GLib.timeout_add(GLib.PRIORITY_DEFAULT, STEP_MS, () => {
            this._bands.x = (this._bands.x - STEP_PX) % (band * BANDS.length);
            return GLib.SOURCE_CONTINUE;
        });
    }

    /** Ends the screensaver, or the wait for one, until the next idle time. */
    _stop() {
        if (this._activeWatch)
            this._idle.remove_watch(this._activeWatch);
        this._activeWatch = 0;
        if (this._retry)
            GLib.source_remove(this._retry);
        this._retry = 0;
        this._hide();
    }

    /** A film began or ended, for example. The idle watch does not fire again until the user was here. */
    _pause() {
        this._hide();
        if (this._activeWatch)
            this._tryLater();
    }

    _hide() {
        if (!this._screen)
            return;
        GLib.source_remove(this._step);
        this._cursor.uninhibit_cursor_visibility();
        this._screen.destroy();
        this._screen = null;
    }

    destroy() {
        this._stop();
        this._idle.remove_watch(this._idleWatch);
        global.backend.get_remote_access_controller()?.disconnectObject(this);
        for (const handle of this._recordings)
            handle.disconnectObject(this);
        Main.screenShield?.disconnectObject(this);
        LoginManager.getLoginManager().disconnectObject(this);
        Main.layoutManager.disconnectObject(this);
        global.display.disconnectObject(this);
    }
}
