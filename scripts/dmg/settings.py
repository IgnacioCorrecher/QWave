# dmgbuild writes the Finder layout directly into the image's .DS_Store.
format = "UDZO"
files = [defines["app"]]
symlinks = {"Applications": "/Applications"}
icon = "assets/QWave.icns"
background = "scripts/dmg/background.png"
window_rect = ((160, 140), (640, 344))
icon_size = 128
text_size = 14
icon_locations = {"QWave.app": (150, 195), "Applications": (490, 195)}
