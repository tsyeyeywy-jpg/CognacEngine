"""A stand-in for the XDG desktop portal's Settings interface, for scripts/portal-test.sh.

It reports a dark color scheme and subpixel text in BGR order with slight hinting, and switches
to light and grayscale 1.5 seconds after the first read.
"""
import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

INTERFACE = "org.freedesktop.portal.Settings"
APPEARANCE = ("org.freedesktop.appearance", "color-scheme")
GNOME = "org.gnome.desktop.interface"


class NotFound(dbus.DBusException):
    _dbus_error_name = "org.freedesktop.portal.Error.NotFound"


class Settings(dbus.service.Object):
    scheduled = False
    values = {
        APPEARANCE: dbus.UInt32(1),
        (GNOME, "font-antialiasing"): dbus.String("rgba"),
        (GNOME, "font-rgba-order"): dbus.String("bgr"),
        (GNOME, "font-hinting"): dbus.String("slight"),
    }

    @dbus.service.method(INTERFACE, in_signature="ss", out_signature="v")
    def Read(self, namespace, key):
        if not self.scheduled:
            self.scheduled = True
            GLib.timeout_add(1500, self.switch)
        value = self.values.get((namespace, key))
        if value is None:
            raise NotFound(f"{namespace} {key}")
        # The real portal wraps the value in a variant twice.
        return type(value)(value, variant_level=2)

    @dbus.service.signal(INTERFACE, signature="ssv")
    def SettingChanged(self, namespace, key, value):
        pass

    def switch(self):
        self.SettingChanged(*APPEARANCE, dbus.UInt32(2, variant_level=1))
        self.SettingChanged(GNOME, "font-antialiasing", dbus.String("grayscale", variant_level=1))
        return False


dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName("org.freedesktop.portal.Desktop", bus)
settings = Settings(bus, "/org/freedesktop/portal/desktop")
GLib.MainLoop().run()
