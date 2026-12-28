"""Spielt das Desktop-Portal für `einstellungen.mjs`, nur in einer eigenen D-Bus-Sitzung (xvfb.sh).

Jede Zeile der Eingabe (0, 1 oder 2) wird zur neuen Vorliebe; 1 heißt dunkel. Ausgegeben werden
`bereit` und jede Nachfrage. Das Ende der Eingabe beendet das Programm.
"""

import os
import sys

from gi.repository import Gio, GLib

GROUP, KEY = "org.freedesktop.appearance", "color-scheme"
PATH, INTERFACE = "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings"
XML = f"""<node><interface name="{INTERFACE}">
<method name="Read"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="v" direction="out"/></method>
<signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
</interface></node>"""

value = 0
loop = GLib.MainLoop()
bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def answer(_bus, _sender, _path, _interface, _method, parameters, call):
    if parameters.unpack() != (GROUP, KEY):
        call.return_dbus_error("org.freedesktop.portal.Error.NotFound", "Unbekannt")
        return
    # Wie das echte Portal: `Read` verpackt den Wert doppelt.
    call.return_value(GLib.Variant("(v)", (GLib.Variant("v", GLib.Variant("u", value)),)))
    print("gefragt", flush=True)


def change(_channel, _condition):
    global value
    # Ohne Puffer lesen, sonst bleiben mehrere Zeilen auf einmal liegen.
    lines = os.read(sys.stdin.fileno(), 4096).split()
    if not lines:
        loop.quit()
        return False
    for line in lines:
        value = int(line)
        parameters = GLib.Variant("(ssv)", (GROUP, KEY, GLib.Variant("u", value)))
        bus.emit_signal(None, PATH, INTERFACE, "SettingChanged", parameters)
    return True


def taken(_bus, _name):
    print("Das Portal gehört schon einem anderen Programm", file=sys.stderr, flush=True)
    os._exit(1)


node = Gio.DBusNodeInfo.new_for_xml(XML)
bus.register_object(PATH, node.interfaces[0], answer, None, None)
Gio.bus_own_name_on_connection(
    bus,
    "org.freedesktop.portal.Desktop",
    Gio.BusNameOwnerFlags.DO_NOT_QUEUE,
    lambda *_: print("bereit", flush=True),
    taken,
)
GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, change)
loop.run()
