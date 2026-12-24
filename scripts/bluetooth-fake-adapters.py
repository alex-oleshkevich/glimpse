#!/usr/bin/env python3
"""Two Bluetooth adapters that exist only in software, with one device near each.

For a virtual machine only: it needs root, the hci_vhci module and Bumble, and
BlueZ treats the adapters as real ones.

  pip install --target /tmp/bumble bumble
  sudo modprobe hci_vhci
  sudo env PYTHONPATH=/tmp/bumble scripts/bluetooth-fake-adapters.py [1|2]

hci0 sees "Alpha Mouse" and hci1 sees "Beta Keyboard", which asks to compare a
code. Both have a battery. Stopping the script removes the adapters.
"""

import asyncio
import struct
import sys

from bumble.controller import Controller
from bumble.core import AdvertisingData
from bumble.device import Device
from bumble.gatt import Characteristic, Service
from bumble.hci import Address, LeFeatureMask
from bumble.host import Host
from bumble.link import LocalLink
from bumble.pairing import PairingConfig, PairingDelegate
from bumble.transport import open_transport
from bumble.transport.common import AsyncPipeSink

SILENT = PairingDelegate.NO_OUTPUT_NO_INPUT
ASKS = PairingDelegate.DISPLAY_OUTPUT_AND_YES_NO_INPUT
DEVICES = [
    ("Alpha Mouse", "F0:F1:F2:F3:F4:01", 0x03C2, 34, SILENT),
    ("Beta Keyboard", "F0:F1:F2:F3:F4:02", 0x03C1, 82, ASKS),
]


class Pair(LocalLink):
    """BlueZ connects from a random address that LocalLink does not look up."""

    def send_acl_data(self, sender, destination, transport, data):
        other = next(c for c in self.controllers if c is not sender)
        held = sender.le_connections.get(destination)
        source = held.self_address if held else sender.random_address
        asyncio.get_running_loop().call_soon(
            lambda: other.on_link_acl_data(source, transport, data)
        )


def controller(name, link, address, **pipes):
    made = Controller(name, link=link, public_address=address, **pipes)
    features = made.le_features & ~LeFeatureMask.LL_PRIVACY
    made.le_features = type(made.le_features)(features)
    return made


async def device(link, name, address, appearance, battery, pairing):
    chip = controller(name, link, address)
    host = Host(chip, AsyncPipeSink(chip))
    made = Device(name=name, address=Address(address), host=host)
    level = Characteristic(
        "2A19",
        Characteristic.Properties.READ | Characteristic.Properties.NOTIFY,
        Characteristic.READABLE,
        bytes([battery]),
    )
    made.add_service(Service("180F", [level]))
    made.pairing_config_factory = lambda _: PairingConfig(
        sc=True, mitm=pairing == ASKS, bonding=True, delegate=PairingDelegate(pairing)
    )
    await made.power_on()
    services = AdvertisingData.INCOMPLETE_LIST_OF_16_BIT_SERVICE_CLASS_UUIDS
    made.advertising_data = bytes(
        AdvertisingData(
            [
                (AdvertisingData.FLAGS, bytes([6])),
                (AdvertisingData.COMPLETE_LOCAL_NAME, name.encode()),
                (AdvertisingData.APPEARANCE, struct.pack("<H", appearance)),
                (services, b"\x0f\x18"),
            ]
        )
    )
    await made.start_advertising(auto_restart=True)
    return made


async def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else len(DEVICES)
    running = []
    for at, near in enumerate(DEVICES[:count]):
        link, pipe = Pair(), await open_transport("vhci")
        address = f"00:00:5E:00:53:{at + 1:02X}"
        pipes = {"host_source": pipe.source, "host_sink": pipe.sink}
        chip = controller(f"C{at}", link, address, **pipes)
        running += [link, pipe, chip, await device(link, *near)]
        print(f"adapter {at} is ready", flush=True)
        await asyncio.sleep(0.5)
    await asyncio.get_running_loop().create_future()


asyncio.run(main())
