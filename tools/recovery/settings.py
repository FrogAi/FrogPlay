# Changes what a dongle with our software keeps
from tools.recovery import flash, records


def change(gone, new):
    # The names that go, and what comes, by its name
    start, size = flash.LAYOUT["settings"]
    settings = records.settings(flash.read(start, size))
    if "country" not in settings:
        raise ValueError("This dongle doesn't have our software's settings. The install puts them in")

    kept = {name: value for name, value in settings.items() if name not in gone} | new
    flash.write(start, records.write_settings(kept).ljust(size, b"\xff"))
