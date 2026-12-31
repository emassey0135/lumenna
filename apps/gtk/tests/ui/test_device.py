"""What GNOME keeps on this computer, its calendars and its contacts' birthdays, added from Settings and
read again as it changes. The service is the private session's own, with nothing in it but what is put there."""

import datetime
import time
import unittest

from gi.repository import Gio, GLib
from harness import Session, pump

SERVICE = "org.gnome.evolution.dataserver"
AT = "/org/gnome/evolution/dataserver"


def at(day, hour=None):
    return f"{day:%Y%m%d}" + ("" if hour is None else f"T{hour:02}0000")


class Kept:
    """A calendar or an address book of GNOME's, open for writing."""

    def __init__(self, kind, version, source):
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.kind = kind
        self.path, self.name = self._call(f"{SERVICE}.{kind}{version}", f"{AT}/{kind}Factory", f"{kind}Factory", f"Open{kind}", "(s)", source)
        self.call("Open")

    def _call(self, name, path, interface, method, takes="()", *args):
        return self.bus.call_sync(name, path, f"{SERVICE}.{interface}", method, GLib.Variant(takes, args), None, 0, 60_000, None).unpack()

    def call(self, method, takes="()", *args):
        return self._call(self.name, self.path, self.kind, method, takes, *args)


class DeviceTest(unittest.TestCase):
    def setUp(self):
        self.today = datetime.date.today()
        self.calendar = Kept("Calendar", 8, "system-calendar")
        zone = "TZID=/freeassociation.sourceforge.net/Europe/London"
        week = datetime.timedelta(days=7)
        self.standup = (
            f"BEGIN:VEVENT\r\nUID:standup\r\nSUMMARY:Standup\r\nDTSTART;{zone}:{at(self.today, 12)}\r\n"
            f"DTEND;{zone}:{at(self.today, 13)}\r\nRRULE:FREQ=WEEKLY\r\nEXDATE;{zone}:{at(self.today + 2 * week, 12)}\r\nEND:VEVENT\r\n"
        )
        moved = (
            f"BEGIN:VEVENT\r\nUID:standup\r\nSUMMARY:Standup moved\r\nRECURRENCE-ID;{zone}:{at(self.today + week, 12)}\r\n"
            f"DTSTART;{zone}:{at(self.today + week, 15)}\r\nDTEND;{zone}:{at(self.today + week, 16)}\r\nEND:VEVENT\r\n"
        )
        trip = f"BEGIN:VEVENT\r\nUID:trip\r\nSUMMARY:Trip\r\nDTSTART;VALUE=DATE:{at(self.today)}\r\nDTEND;VALUE=DATE:{at(self.today + datetime.timedelta(days=2))}\r\nEND:VEVENT\r\n"
        self.calendar.call("CreateObjects", "(asu)", [self.standup, trip], 0)
        self.calendar.call("ModifyObjects", "(assu)", [moved], "this", 0)
        self.addCleanup(lambda: self.calendar.call("RemoveObjects", "(a(ss)su)", [("standup", ""), ("trip", "")], "all", 0))
        self.session = Session([])
        self.addCleanup(self.session.close)

    def add(self, button):
        """Adds what `button` of the Accounts page adds, answering that it is meant."""
        self.session.press("Control+comma")
        self.session.wait_for_window("Settings")
        tabs = [tab.get_name() for tab in self.session.find_all("page tab")]
        self.session.press(*["Control+Page_Down"] * tabs.index("Accounts"))
        self.session.tab_to(f"{button}…", most=12)
        self.session.said(within=0)
        self.session.press("Return")
        self.session.wait_for_window(f"{button}?")
        self.session.tab_to(button.split(" on ")[0].split(" from ")[0])
        self.session.press("Return")
        end = time.monotonic() + 60
        said = []
        while time.monotonic() < end and not any("Added" in one or "added" in one for one in said):
            said += self.session.said(within=1)
        return said

    def day(self, days):
        """What that day has on it."""
        return self.session.lum("plan", str(self.today + datetime.timedelta(days=days)))

    def test_the_calendars_here_are_followed_and_an_event_changed_is_read_again(self):
        said = self.add("Add Calendars on This Device")
        self.assertTrue(any("2 events" in one for one in said), said)
        self.assertIn("Standup", self.day(0))
        self.assertIn("Trip", self.day(1))
        self.assertIn("Standup moved", self.day(7))
        self.assertIn("No blocks", self.day(14))
        self.assertIn("Standup", self.day(21))

        self.calendar.call("ModifyObjects", "(assu)", [self.standup.replace("SUMMARY:Standup", "SUMMARY:Review")], "all", 0)
        end = time.monotonic() + 200
        while time.monotonic() < end and "Review" not in self.day(0):
            pump(2)
        self.assertIn("Review", self.day(0), "it is read again a minute or so on, not an hour")

    def test_birthdays_come_from_the_contacts_here(self):
        book = Kept("AddressBook", 10, "system-address-book")
        cards = [
            f"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Kim Lee\r\nN:Lee;Kim\r\nBDAY:1992-{self.today:%m-%d}\r\nEND:VCARD\r\n",
            f"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Sam Poe\r\nN:Poe;Sam\r\nX-EVOLUTION-ANNIVERSARY:2016-{self.today:%m-%d}\r\nEND:VCARD\r\n",
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Nobody\r\nN:Nobody\r\nEND:VCARD\r\n",
        ]
        made = book.call("CreateContacts", "(asu)", cards, 0)[0]
        self.addCleanup(lambda: book.call("RemoveContacts", "(asu)", made, 0))
        self.add("Add Birthdays from Contacts")
        today = self.day(0)
        self.assertIn("Kim Lee’s birthday", today)
        self.assertIn("Sam Poe’s anniversary", today)
        self.assertNotIn("Nobody", today)


if __name__ == "__main__":
    unittest.main()
