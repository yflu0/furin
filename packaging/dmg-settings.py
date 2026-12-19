"""Finder layout for the read-only installer."""
import os

files = [defines["app"]]
symlinks = {"Applications": "/Applications"}
background = defines["background"]
window_rect = ((160, 140), (660, 400))
icon_locations = {"Furin.app": (170, 214), "Applications": (490, 214)}
icon_size = 100
text_size = 13
default_view = "icon-view"
arrange_by = None
show_status_bar = show_toolbar = show_sidebar = show_pathbar = False
format = "UDZO"

def create_hook(mount_point, _options):
    # Finder's alias points to dmgbuild's root TIFF. Keep one inode for both paths.
    directory = os.path.join(mount_point, ".background")
    os.mkdir(directory)
    os.link(os.path.join(mount_point, ".background.tiff"),
            os.path.join(directory, "dmg-background.tiff"))
