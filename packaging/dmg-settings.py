# dmgbuild settings: declarative, headless, reproducible (no Finder or AppleScript).
# No bitmap background on purpose: Finder's own background follows the system light/dark theme,
# a baked image cannot. Usage: dmgbuild -s packaging/dmg-settings.py -D app=/path/App.app "Vol" out.dmg
import os

app = defines.get("app", "dist/Lingonberry Router.app")  # noqa: F821 (dmgbuild injects `defines`)
appname = os.path.basename(app)

format = "UDZO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}
icon_locations = {appname: (160, 170), "Applications": (500, 170)}
background = None
window_rect = ((200, 200), (660, 400))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
icon_size = 128
text_size = 14
