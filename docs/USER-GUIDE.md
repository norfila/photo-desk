# Photo Desk user guide

The full description of how Photo Desk works. The [README](../README.md) is the short overview.

The guide names keys and places as they are on Windows. What is different elsewhere:

| On Windows | On a Mac | On Linux |
| --- | --- | --- |
| **Ctrl**, **Alt** in keys and clicks | **⌘**, **⌥**; the app shows the keys with the Mac's signs | the same |
| **F11** | **⌃⌘F** or the green button | the same |
| right-click | also a click with **⌃** held | the same |
| Explorer, **Show in Explorer** | the Finder, **Show in Finder** | the file manager, **Show in folder** |
| the menus **File**, **Edit**, **View**, **Photos** and **Help** in the window | in the menu bar at the top of the screen | in the window |
| **File → Preferences…**, **Help → About Photo Desk** | both in the menu **Photo Desk**, the first one | the same |
| **Preferences → System → Set up double-click opening…** | asks once for each kind of photo ([how](#open-photos-by-double-click)) | sets all kinds at once |
| a second window | not there | not there |
| **Top row in place of the title bar (trial)** | not there | always so, without a setting |

The menus on a Mac follow the window in front: while the location editor is, they select
its rows, and while a question or the preferences are open, nothing in them can be chosen.
Their keys with **⌘** also work while you type, except those a text needs itself
(**⌘A**, **⌘C**, **⌘V**, **⌘X**, **⌘Z**). On most Mac keyboards the keys **F1** to **F12**
need **fn**.

## Open the viewer

On Windows, open Photo Desk from the start menu if you installed it with
**photo-desk-<version>-windows-x64-setup.exe**. Otherwise extract the downloaded
**photo-desk-<version>-windows-x64-portable.zip** completely, then
open **Photo Desk\Photo Desk.exe**. Keep the executable, `codecs` folder,
runtime DLLs, and `licenses` folder together when moving the portable app. On a Mac open
Photo Desk from the Applications folder, on Linux from the list of programs; the
[README](../README.md#install) says how to install it.

From this source checkout, double-click **Photo Desk.lnk** on Windows to open the compiled
app directly. Building the canonical release refreshes this shortcut automatically.
**Photo Desk.vbs** is also available; its launcher prefers `dist\Photo Desk\Photo Desk.exe`, then
`build\rust\release\photo-desk.exe`.
It does not install anything automatically. The old `run.cmd` entry point forwards to that
launcher, but Windows starts a command shell for batch files. Use the shortcut or
executable for normal opening without that shell.

The folder view has a single toolbar. It starts with the folder tree button and, on
Windows and Linux, the five menus; a Mac has them at the top of the screen. They are
sorted by what they act on, like digiKam's. Each entry shows its key on the right, and
in the window most have the same icon as the matching button:

- **File**: the folder you are in, **Open folder…**, **Open photos…**, **Recent
  folders**, the CSV export, and **Preferences…**.
- **Edit**: **Undo the last keyword change**, **Select all**, and **Select none**.
- **View**: **Photo only**, **Hide panels**, **Fullscreen with panels**, the
  slideshow, the **Info overlay** (off, set 1, set 2), and **Thumbnails** (GPS badges
  and keywords under the thumbnails). The views, the panels and the zoom have buttons
  in the toolbar, so they are not repeated here.
- **Photos**: **Rating**, **Flag**, **Keywords…**, **Edit location on the map…**,
  **Position** (copy and paste coordinates, and **Propose from nearby photos…**),
  **Copy to folder…**, **Move to folder…**, and **Show in Explorer**. It is the same list as the right-click menu
  of a photo and of a thumbnail.
- **Help**: **Keyboard shortcuts** and **About Photo Desk**: the version, the folder
  where the settings are kept, and the third-party licenses.

The preferences list their sections on the left (General, Appearance, Viewing, Info
overlay, Files, Keyboard, System) and each setting as a row that says what it does. A
click anywhere on a switch's row turns it on or off; nothing changes until **Save
preferences**.

**Open folder…** shows the folder's photos together with those of all its subfolders,
however deep. **Include subfolders**, the small tree icon at the top of the folder
tree, switches that off and on; the choice is remembered. Hidden and system folders
are left out, and a subfolder that cannot be read is skipped. A photo opened from
Explorer still comes with the photos of its own folder only.

With one menu open, moving the pointer onto another opens that one. Next in the
toolbar come the photo position and the **Filter** button, which shows or hides the
filter bar. It is lit, with the number of rules, only while a filter is applied. Then
one switch for what the folder view shows: **Grid**, **Photo**, **Compare**,
**Statistics**, or **Map** (icons only in a narrow window). On the right are fullscreen, photo
information and, with a photo shown, the zoom number. The window's title bar names
the photo and its folder. With nothing open, the toolbar leaves out the position, the
filter and the zoom, and the window offers **Open a folder** and **Choose photos**.
On Linux there is no title bar: minimize, maximize and close are at the right end of the
toolbar, and the window is moved by the toolbar's empty stretch.

The zoom number opens **Size and rotation**: zoom in and out, **Fit entire photo**,
**Fill viewing area**, **Actual pixels (100%)** (the size in use is ticked), and the
two rotations.

Open photos or a folder from the **File** menu, drop them onto the window, or pass paths:

```powershell
& ".\Photo Desk.vbs" "D:\Photos\DSC_1234.NEF"
& ".\Photo Desk.vbs" "D:\Photos\2026"
```

```sh
open -a "Photo Desk" Photos/DSC_1234.NEF    # on a Mac
photo-desk Photos/DSC_1234.NEF              # on Linux
```

Opening one image discovers the supported photographs beside it for previous/next
navigation. Opening several files uses that selection. A folder opens its immediate
contents in natural filename order. Later Explorer opens are forwarded to the running
viewer, so double-clicking another photo replaces the one you are looking at.

To look at a photo in a separate window instead on Windows (to compare two photos, or keep
a folder open while checking another), hold **Ctrl** while you double-click it in
Explorer and keep holding it until the new window appears, or right-click the photo
and choose **Open in new Photo Desk window** (on Windows 11 it is under **Show more
options**). Ratings and flags set in several windows at once are all kept. The
executable accepts `--new-window` for the same behavior.

### Open photos by double-click

On Windows, open **File → Preferences… → System** and
choose **Set up double-click opening…**. Choose Photo Desk in Windows Default apps for the
image types you want. Registration applies to your account and leaves Windows'
default-app choice under your control. The installer does the registration unless you clear
**Offer Photo Desk for photos under "Open with" in Explorer**, and removing the app takes
it back; the choice in Default apps is still yours. Keep the portable folder at its final location
before registering it. The executable also accepts `--setup-defaults` for this setup.
If the registered executable was moved, or the registration opens photos through a
script launcher (which briefly shows a terminal window), the viewer points that
existing registration back at itself the next time it starts, and
adds the **Open in new Photo Desk window** entry if it is missing.

On a Mac, open a folder with your photos, then **Photo Desk → Preferences… → System** and
choose **Set up double-click opening…**. It is about JPEG, HEIC, PNG and TIFF and the RAW
kinds in the open folder; newer versions of macOS ask once for each kind. Photo Desk has
to be in the Applications folder. For any other kind, select a photo in the Finder, choose
**File → Get Info**, pick Photo Desk under **Open with** and click **Change All…**; that is
also the way back to another app. For a single photo, right-click it and choose **Open
With**.

On Linux, open **File → Preferences… → System** and choose **Set up double-click
opening**. To go back, right-click a photo in the file manager, choose **Open With…** and
make another app the default for this kind of file. The system has no name for the RAW files of some
cameras; open these from inside Photo Desk.

## Viewing and reviewing photographs

**Fit** shows the entire photograph, preserving its proportions. **Fill** reaches all
edges of the viewing area and crops overflowing edges. **100%** uses actual image
pixels. All three are in the menu under the zoom number, in the folder view's toolbar
and on the photo view's floating toolbar. Zoom with the wheel, **Ctrl+=** / **Ctrl+−**, or toggle between fit and 100%
with **Z** or **Space**; drag to pan when zoomed in. View rotation does not rewrite
the image.

The filmstrip scrolls with the mouse wheel, one thumbnail per notch. The grid, the
panels and lists scroll as far per notch as Windows' mouse settings say ("lines to
scroll at a time"; at the usual 3 lines, about as far as a web browser), always 3 lines on
Linux, and on a Mac the further the faster you turn the wheel. The
wheel zooms the photo and the map by the same step whatever that setting is. On a Mac's
trackpad, two fingers do what the wheel does, and spreading them zooms too. Drag the
filmstrip's top edge to make it taller or smaller; the thumbnails grow with it, and the height is
kept. When you step through the photos with the keys, the filmstrip stays where it is
until the photo would leave it, and then moves only as far as it must, as in
Lightroom. **Preferences → Viewing → Keep the shown photo in the middle of the
filmstrip** centres the photo every time instead. Double-click a thumbnail (or press **E**) to open the focused photo
view; **Esc** returns to the folder. As in ImageGlass, double-clicking the photo shows actual
pixels at the spot you clicked, and double-clicking again (also after zooming with the
wheel) returns to the whole photo. **F** shows only the photo, fullscreen (Lightroom's
full-screen preview). **F11** makes the window itself fullscreen, as in browsers and
Explorer, and keeps whatever layout you are in, such as the folder view with its
filmstrip and panels. **Esc** steps back one level at a time. Double-click the
window's title bar (on Linux the toolbar's empty stretch) to maximize it. The window reopens the way you left it, including
maximized, on the same monitor. A compact floating toolbar sits at the
top center of the photo. It overlays the image without reserving a full-width strip
or reducing the canvas. Wider windows add the filename, camera, and available
aperture, exposure, and ISO details; narrower windows keep the essential controls.

Use the **pin** button, **T**, or **F10** to switch between keeping the toolbar visible and
automatically hiding it. With the toolbar unpinned, moving to the top edge reveals
it. It stays visible while you use its controls or the **More** menu, including when
the pointer moves down into the menu. **More** lists only what the toolbar is not
already showing at the current window width. Right-click the image for the full menu.
**Esc** leaves fullscreen first, then returns to browsing.

Preferences remember the opening view, **Always show the toolbar over the photo**,
fullscreen, Fit/Fill choice, photo background, and slideshow interval.
**Appearance → Color mode** chooses a light or a dark window; **As Windows** (**As macOS** on a
Mac, **As the system** on Linux) follows the system's setting and changes with it. **Photo background** is **As color mode** by
default, so the photo area, the floating toolbar and the labels on a photo are light or
dark with the rest of the window. **Always dark** keeps a charcoal background for
judging colour, also in the light color mode; the toolbar and labels on it are then dark
too. Focused photos
use Fill by default; choose Fit in preferences to keep every edge of the photo visible.

**Top row in place of the title bar (trial)** in the preferences on Windows removes the window's
title bar: minimize, maximize and close move to the right end of the top row, and the
window is moved by the empty stretch of that row. The focused photo view gets a slim
strip with the photo's name instead. In a narrow window the view switch shows icons
only and the Filter button its icon, to keep that stretch. The window keeps
its Windows frame, so snapping, resizing, the shadow and the rounded corners are
Windows' own. It is off by default; switch it off again if the window does not move,
resize or snap as usual.

The viewer includes 0–5 star ratings, pick/reject flags, CSV export, an organized
metadata panel, an RGB histogram or a color wheel, GIF playback, and a slideshow. Rate with **0–5** or
the stars in the information panel (click the current star again to clear it), and flag
with **P**, **X**, and **U** or the pick, unflagged, and reject flags below the stars,
as in Lightroom Classic. Holding **Shift** with a rating or flag key also moves to
the next photo, as in Lightroom Classic.

Press **I** for the info overlay, as in Lightroom: a few lines about the photo over
its top left corner. Each press goes on: set 1 (file name, date and time taken,
dimensions), set 2 (shutter speed, aperture and ISO; focal length and lens; camera),
nothing. **Preferences → Info overlay** chooses the three lines of each set from file
name, folder, date and time, dimensions, file size, the exposure values together or
one by one, focal length, lens, camera, keywords, GPS position, title and
description, and moves the overlay to the top right corner. A line the photo has
nothing for is left out, and a line longer than the photo area ends in "…". In the
focused photo view the lines move below the toolbar when it is pinned and would
cover them. The overlay is not drawn in the compare view.

Press **Ctrl+I** (or the round **i** button) for photo information. In the folder
views (grid, photo with filmstrip, statistics, map) the panel stays as you left it,
shown or closed, also after a restart; in the photo view it starts closed. At its top,
**Histogram** and **Color wheel** switch between the RGB histogram and a color wheel
of the kind video scopes draw: gray lies in the middle, stronger colors further out,
and the direction is the hue (red at the top left, blue at the right, yellow at the
left). The dots on the rim are the pure colors, the short marks three quarters of
the way to them, and the solid line is where skin tones fall. A color cast shows as
a cloud that sits off the middle.

The panel lists every metadata field the file contains,
grouped into File and image, Camera and lens, Exposure, Date and time, Location, Color
and rendering, and Author and rights, followed by collapsible raw EXIF, XMP, IPTC, RAW,
and PNG sections. **Show empty fields** adds the standard rows this photo leaves blank;
the choice is remembered. Search filters fields by name, tag, or value.
Right-click a value to copy it or to filter the folder by it: **Filter by this value**,
**Exclude this value**, **At least / At most this** for numbers, and **Taken this day /
before / after** for the capture date. The view stays as it is, and a note says how
many photos the filter now shows. Embedded
ICC profiles are converted to sRGB where supported. The histogram describes the
displayed rendering; it is not a linear RAW sensor histogram. This is a viewer and
culling tool, with no image editing or RAW development controls.

### Thumbnail grid

A folder is browsed in one of two ways, chosen in the top row or in **View**: **Grid**
(**G**) fills the window with thumbnails, **Photo** (**Shift+G**) shows one photo above
the filmstrip. The viewer remembers which one you used last and opens folders in it;
a photo opened from Explorer is always shown as a photo. **Esc** in the statistics,
the map, the compare view or the focused photo view comes back to it.

In the grid, **Left** and **Right** move by one photo, **Up** and **Down** by a row,
**Page Up** and **Page Down** by a screenful, **Home** and **End** to the first and
the last photo. The slider at the top right sets the size of the thumbnails; it is
remembered. Selecting, the right-click menu, stars, flags and badges work as in the
filmstrip. Double-click a thumbnail, or press **E** or **Enter**, for the focused
photo view. Only the thumbnails of the rows in view are loaded, so a large folder
opens as quickly as a small one. A large camera JPEG first shows the small picture the
camera stored inside it, so the rows fill at once even from a hard disk, and turns
sharp when its real thumbnail is ready. Thumbnails are kept on disk: in a folder seen
before, even after a restart, the real thumbnails are there at once.

### Sorting

**Sort by**, at the top of the grid and of the filmstrip, puts the folder in order of
file name, capture date, date modified, rating or file type. The arrow beside it turns
the order round; pointing at it says which way it runs, such as *Newest first* or
*A to Z*. The order holds for the grid, the filmstrip and the Left and Right keys, and
it is remembered. Photos without a capture date come last either way round; photos
with the same value are in order of their names.

Capture dates and ratings are read from the photos first. Until that is done a note
says so, and the folder is put in order once it is. A rating you give afterwards does
not move the photo; choose the order again (or open the folder again) for that, so a
photo does not jump away while you are culling.

### Folder tree

**Ctrl+B** or the button at the left end of the top row shows
a panel of folders on the left. Add the folder that holds your photos with the folder
button at the top right of the panel; its subfolders appear under it, and a thin line
shows how far each folder reaches. The arrow at the right end of a folder (or a double-click)
opens and closes it in the tree, a click on its name shows its photos, with those of
its subfolders while the subfolder switch beside the folder button (the small tree
icon) is lit (the folders that are shown along are tinted). **Ctrl+click** adds another
folder to what is shown, or takes one away again, so several folders can be looked at
together. **Ctrl+click** on a folder inside a shown one leaves that folder (and what
is inside it) out, and the tint goes; the same again brings it back. A plain click on
a folder always shows it whole. **Shift+click** shows the folders from the one you
clicked last down (or up) to this one, as the tree lists them; **Ctrl+Shift+click**
adds them to what is shown. The view you are in stays while you add and take away
folders. Right-click a folder for **Show its photos**, **Show its photos as well** or
**No longer show its photos**, **Show in Explorer** and,
for a folder you added, **Remove from the tree** (which removes the entry, never the
folder). Drag the panel's edge to make it wider or narrower. The panel is not shown
in the focused photo view.

A folder's subfolders are listed when you
open it in the tree, in the background, and listed again each time you open it there;
hidden and system folders are left out, on a Mac also what the Finder shows as a single
file, such as the library of the Photos app, and a folder that cannot be read then (a
drive that is not plugged in) turns grey. A folder you open with **File → Open
folder…**, a recent folder, one you drop on the window or open from Explorer joins the
tree, shown open; if it lies inside a folder that is in the tree already, the tree
opens down to it instead. A photo opened on its own does not add its folder. Folders you click in the tree are not added to the recent
folders in **File**. As with every way of opening a folder, the filter is cleared.

The photos of the folders in the tree, and of every folder inside them, are prepared
in the background, so that they open at once: first their details (for the filter,
sorting and the map), then their thumbnails. This starts shortly after Photo Desk
does; the small ring beside **Folders** fills as it goes, and resting the pointer on it
shows how many photos are done. It pauses while photos you look at are listed or
loading (the ring then turns grey) and carries on where it stopped after a restart;
photos prepared before are only checked for changes. A photo that made Photo Desk close
while it was being prepared is left out from then on; it is still read when you open
it. **Remove from the tree** also deletes what was kept for that folder, except what
another folder in the tree still covers and what is on screen.

### Select several photos, copy or move them

In the filmstrip, **Ctrl+click** adds a photo to the selection or removes it, and
**Shift+click** selects every photo between the last one you clicked and this one.
**Ctrl+A** selects all photos the filter shows and **Ctrl+D** goes back to one photo.
The photo shown and rated is the active one, outlined as before; the others are
outlined more faintly. As in Lightroom Classic's Loupe, the rating and flag keys apply
to the active photo only. **Rating** and **Flag** in the right-click menu and in the
**Photos** menu apply to the whole selection, and say how many photos they change
("Rating · 3 photos"). The arrow keys, a plain click, and the slideshow go back to one
photo. With two or more photos selected, **C** compares the active photo with the next
selected one.

Right-click a thumbnail for **Copy to folder…**, **Move to folder…**, and **Show in
Explorer**. Right-clicking inside the selection acts on the whole selection; a photo
outside it is selected alone first. The photo's own right-click menu has the same
entries; in the photo view and while comparing they act on the photo you see. The
folder dialog starts where you last copied or moved photos to.

- Nothing is overwritten. A photo whose name is already taken in the destination is
  skipped, and a note says how many were skipped.
- A RAW or HEIC photo's `.xmp` sidecar, which holds its rating, flag, and Lightroom
  settings, goes with it. A JPEG beside a RAW of the same name leaves the RAW's
  sidecar where it is; when a RAW and a HEIC share one sidecar and only one of them
  moves, the sidecar is copied so both keep it.
- Moving to another drive copies and then deletes, keeping the files' modified date,
  as Explorer does. On a Mac and on Linux the copy is compared with the original first, and
  a Mac's tags and other attributes come along. Moved photos leave the filmstrip; the next photo that stayed is
  shown. Until a move is done, its photos cannot be rated or flagged.
- A photo that is locked in the Finder, or whose permissions forbid deleting it, is not
  moved. A copy of it is protected in the same way.
- Ratings kept only in Photo Desk (for example for WebP or GIF, or with saving to
  files switched off) follow the photos to their new place.

### Keywords

The right panel has three tabs, **Information**, **Keywords** and **Location** (see
[Place photos on the map](#place-photos-on-the-map)); **Ctrl+K** opens the second
one. Keywords are stored in the photo files themselves, in the fields that
Lightroom Classic and digiKam use, so they travel with the photos and need no database.

- **Give a keyword**: type in **Add a keyword…**. The list below the box offers the
  keywords that fit; **Up** and **Down** choose one and **Enter** gives it to the photo.
  A name that is not in the list yet is offered as **Create “…”**. `Parent / Child`
  makes a keyword below another, and giving a photo the child gives it the parent too.
- **Take one away**: click the × on its chip, or its tick in the tree. Taking a parent
  away takes its children along.
- **The tree** lists the keywords of the list in use, with lines that link each one to the
  group it is in, and the number of photos in the open folder that carry it. A click
  on that number shows only those photos (the keyword filter rule). **Search the
  keyword list** narrows the tree. Right-click a keyword for **New keyword below…**,
  **Rename…**, **Move to the top level**, **Delete…**, and **Remove from the list**
  (the photos keep the keyword).
- **New keywords**: the tag button beside **Search the keyword list** makes one at the
  top level, **New keyword below…** one inside another; type the name and press
  **Enter** (**Esc** leaves it). A new keyword is only a name in the list until you
  give it to a photo.
- **Lists**: **List** above the tree switches between keyword lists, for example one
  for animals and one for people. Its menu makes, renames and deletes lists. Each list
  has its own tree, the type-ahead offers the keywords of the list in use, and a new
  list starts empty. Right-click a keyword for **Move to list** to move it, with those
  below it, into another list. Lists only hold names: deleting one, or moving a keyword
  between lists, leaves every photo as it is.
- **Groups**: drag a keyword onto another to move it, with everything below it, into
  that group, as in digiKam. While you drag, the search row reads **Drop here: to the
  top level**; drop it there (or use **Move to the top level**) to take it out of
  every group. If the group already has a keyword of that name, the two become one.
  The photos that carry the keyword get it in its new place, and a group they no
  longer need is taken off them. **Esc** cancels the drag.
- **Delete…** takes the keyword, and those below it, out of the list and off the
  photos that carry it.
- **Several photos**: with a selection in the filmstrip, the tab works on all of it.
  A box with a dash, and a chip with an outline, mark a keyword that only some of the
  selected photos have; one click gives it to all of them.
- **Ctrl+Z** takes back the last keyword change, in the files too, and puts back a
  keyword that was moved, renamed, deleted or removed from the list.
- **Rename…**, moving and **Delete…** change the list and the photos in the folders
  shown now, also those the filter hides. Before moving or deleting changes photos, a
  dialog says how many and asks. Photos in other folders keep the keyword as it was;
  to bring it back into the list, show them and choose **List → Add the keywords of
  the folders shown**.
  To change all of them, first show the folder they are all in, with its subfolders;
  there is no library-wide database that could do it for you. Right after a folder
  opens, these wait until the viewer has read the photos' keywords.
- **Keywords under the thumbnails**: **View → Thumbnails → Keywords under thumbnails** writes each
  photo's keywords under its name in the grid and the filmstrip, the last part of each
  (`Buche` for `Natur / Wald / Buche`); point at the line for the full paths. A
  filmstrip too low for the extra line leaves them out.

Keywords that are already in your photos do not join the list by themselves, so a
folder full of keywords does not crowd the tree; the chips above it still show a
photo's own. **List → Add the keywords of the folders shown** adds those of the photos
shown to the list in use, and **List → Read keywords from a folder and its
subfolders…** (or **Read keywords from this folder and its subfolders** in a folder's
right-click menu in the tree) collects them from a whole tree of folders at once, in
the background, without changing a file.

The tab says so when it cannot change a photo: WebP, GIF, BMP and similar formats have
no place for keywords (in a selection, such photos are left out and the tab says how
many), and with **Save ratings, flags, keywords and positions in the
photo files** switched off the tab only shows what the files contain. A photo whose metadata the
viewer cannot change safely is left exactly as it was, and a note names it and the
reason.

### GPS badges

**View → Thumbnails → GPS badges on thumbnails** puts a small map pin on every filmstrip thumbnail
whose photo has a GPS position, as Lightroom's thumbnail badges do. Positions are read
in the background the first time, so the badges appear as they are found; the choice
is remembered. The badges use the same positions as the map and the **GPS position**
filter rule, which shows only the photos with (or without) a position.

A **hollow pin** in the same corner marks a photo that has no position but could get
one proposed: the same camera took a photo with a position shortly before or after
(see *Positions from nearby photos*). Rest the pointer on it to read which photo that
is; click it to open the location editor with this photo and its proposal. Nothing
is proposed or written by the pin itself.

To see only these photos, add the filter rule **GPS position can be proposed**. It
works with the badges off too. Select all (**Ctrl+A**) and choose **Photos → Propose
from nearby photos…** to go through them in one pass; a photo leaves the filter once
its position is applied.

### Compare two photos

**Compare** in the toolbar, or **C**, shows the selected photo beside another one, as
in Lightroom Classic's Compare view: the **Select** on the left and the **Candidate**
(at first the photo after it) on the right, each with its name, stars, and flag
underneath. The filmstrip stays below; the candidate is outlined there.

- **Left / Right** step the candidate through the folder; the select stays.
- **Up** makes the candidate the select, and the photo after it (or, at the end of
  the folder, before it) the new candidate, never the old select.
- **Down** swaps the two. Both also have buttons next to **Compare**.
- Click a side to make it active (outlined). Ratings, flags, zoom, rotation, the
  information panel, and the right-click menu apply to the active side, and a photo
  clicked in the filmstrip replaces it. Clicking the other side's photo in the
  filmstrip only makes that side active; the photos stay where they are.
- Zoom and position are linked, so both sides show the same detail at the same
  zoom. The lock button switches the link off to zoom each side on its own.
- **Compare** or **C** again, **G**, or **Esc** leaves; **E** opens the active side's
  photo in the photo view.

### Statistics

**Statistics** in the toolbar, or **Ctrl+Shift+S**, shows charts of the photos the
filter shows in place of the photo. While a filter applies, **Count:** above the
charts switches between **Filtered photos** and **Whole folder**, each with its
number of photos. It starts with six charts: photos over time, lenses, focal lengths, ratings,
ISO, and when photos are taken (weekday × hour).

- **Add chart** puts a new chart at the end and opens its editor; the **pencil** on a
  chart opens the editor for that one. The editor stands beside its chart, and every
  choice changes the chart at once: there is nothing to save. The tick, **Esc** or a
  click elsewhere closes it; the bin removes the chart.
- In the editor, choose the field to **Show** (camera, lens, ISO, focal length,
  aperture, shutter speed, rating, flag, file type, keywords, city, and the other
  metadata fields) and how to draw it (**As**). Text fields become bars; numbers become
  groups, or dots **against** another number (aperture against focal length); the
  capture date is drawn over time, as a typical year, week or day, or as a heatmap
  (see **Dates** below). **Name** gives the chart a title of your own.
- **Dates** can be drawn three ways (**As**):
  - **Over time**, with a **Step**: by year, month, week (Monday to Sunday), day or
    hour. **Auto** picks hours, days, months or years as the dates span, and names
    the step it picked ("Auto · Month"). The step is also a list in the chart's
    header, so changing it needs no editor. A step that would give more than 400 bars
    gives way to the next coarser one, and the line under the chart says so.
  - **Typical**: a **Year** (the twelve months), a **Week** (the seven days) or a
    **Day** (the 24 hours), summed over all years: in which months, on which days,
    at what time you photograph most. These bars are read, not clicked: the filter
    has no rule for "every June".
  - **Heatmap**, with a **Layout**. **Year × month** is a row per year with a cell
    per month, the latest year on top; click a month to filter to it. **Calendar**
    is a strip per year with a cell per day, weeks as columns and Monday at the top;
    click a day to filter to it. **Weekday × hour** shows when photos are taken and
    is read, not clicked. A darker cell holds more photos, on one scale for all
    years. Twelve years of months and two years of days fit a chart; the arrows in
    its header reach the earlier and later years.
- **Groups** in the editor says how a chart of numbers forms its bars. **Automatic**
  is described next. **Each value** gives every value its own bar, for a few prime
  lenses or a phone. **Even steps** takes the width of a step (10 for 10 mm).
  **Own** takes the edges you type, starting from the automatic ones: `24, 35, 70,
  200`; shutter speeds as `1/250, 1/60, 1`. Separate edges with commas, semicolons or
  spaces; where the decimal mark is a comma, `1,4; 2; 2,8`. Photos under the first
  edge and from the last edge up get bars of their own. A choice that cannot be drawn
  (no width yet, or more than 120 bars) shows the automatic groups, and the line under
  the chart says so.
- **Automatic groups** follow the scale photographers use: focal lengths in classes
  (16, 24, 35, 50, 85, 135, 200, 400, 600 mm), ISO and aperture in full stops, shutter
  speeds in steps of two stops. Other number fields, such as the width, get a bar per
  value while there are few and round steps otherwise. A group runs from its lower
  edge up to, but not including, the next: a photo at 35 mm counts in 35–50. Groups
  without photos at either end are left out; an empty one in between stays, so a gap
  shows. A narrow chart names the edges between the bars instead of each group; point
  at a bar to read its range.
- **Focal length** is counted as **35 mm equivalent**, so a phone and a full-frame
  camera stand on one scale; **As recorded** in the chart's header, or **Unit** in the
  editor, shows the lens's real focal length instead. Where a file does not state its equivalent, the line under the
  chart says how many photos are left out. **Set crop factor…** lists those cameras:
  enter each camera's crop factor (1.5), or what its lens equals (28 mm), and its photos
  join the chart. Where the files state the sensor's size, the list offers the factor
  that follows from it (**Use 1.62**); it is wrong for cropped or resized copies, so it
  is only taken when you click it. Crop factors are saved with the preferences. The
  filter's **35 mm equivalent** field and the information panel use them too; the
  panel marks such a value as calculated.
- **Bar height** counts photos, or shows the average, lowest, or highest value of a
  number field per bar, such as the average ISO per lens. A lens none of whose photos
  has that value gets no bar.
- **Click a bar** to filter to its photos: a lens is added to the filter, a day, a
  week, a month or another range replaces the field's earlier range. A group of numbers adds two rules, from its
  lower edge (≥) and below its upper one (<). Charts update as the filter changes.
- The pencil changes a chart and the bin removes it. **Default charts** brings the
  starting set back. Charts are saved with the preferences and travel with an
  exported settings file.

### Map

**Map** in the toolbar, or **Ctrl+Shift+M**, shows where the photos the filter shows
were taken. Positions come from the photos' GPS data, including Lightroom's XMP
sidecars for RAW files (positions set in Lightroom's Map module reach the viewer
once Lightroom saves metadata to the file).

- Each photo is a small picture of itself on the map; photos close together share one
  marker with their number. Zooming in parts the groups and zooming out joins them;
  the markers do not jump about while you zoom. With more than about 60 markers in
  view they become dots, until you zoom in. Drag to move the map, use the wheel to zoom.
- **The panel beside the map** lists the places in view, in the order the photos were
  taken: each with its name, its days or where it is, and a line of its photos.
  Pointing at a place lights its marker; pointing at a marker lights its place.
- **Click a marker or a place** to open its photos in the panel: one photo large, its
  name, date, rating and flag, and all the photos of the place below it. The map stays
  where it is, and the place's markers get a ring. Click a thumbnail to show it large;
  **Left** and **Right** (or the arrows on the large photo), **Home** and **End** step
  through the place's photos only, and so do the ratings and flags that move on
  (**Shift+0–5**, **Shift+P**, …). Pointing at a thumbnail marks its spot on the map.
- **Page Up** and **Page Down**, or the arrows beside **2 of 7** at the top of the
  panel, open the place before or after it in the order taken, and the map follows.
  The target button zooms to the place; **×** or **Esc** closes it, and so does a
  photo picked elsewhere, in the grid for instance. A photo that leaves the map
  (hidden by the filter, moved to another folder, its position taken away) leaves
  the open place too.
- **Double-click** the large photo, a thumbnail or a single photo's marker, or press
  **E** or **Enter**, for the photo alone; **Esc** or **Back** returns to the map with
  the place still open. Double-clicking a group comes closer until its photos part.
- A place is named after the **City** of its photos, the two most frequent; without
  one, after its days. Nothing is looked up online.
- **Right-click a marker** for **Open these N photos**, **Zoom in on them**, and its
  coordinates (see below). **Show all photos** in the map's corner zooms to every photo
  with a position.
- **Filter to this area** (the filter button at the top of the panel, or the map's
  right-click menu), or holding **Shift** and dragging a box, adds a
  **GPS position in …** rule to the filter. In the filter search, **GPS position**
  also finds every photo with (or, with **is empty**, without) a position, and with
  **can be proposed** the photos without a position that could get one from a nearby
  photo.
- The line in the map's bottom-left corner counts the photos on the map. **Place…**
  there opens the location editor with the photos that have no position.
- The last corner button chooses the map and **Route**, a line through the places in
  the order the photos were taken, with an arrow where it reaches each place.
  **Built-in** (Natural Earth country outlines) works offline and sends nothing
  anywhere. **Streets** is OpenStreetMap's street map, **Satellite** cloud-free
  satellite images (Sentinel-2 cloudless by EOX: 10 m per pixel, sharp for landscapes
  and towns, not for single streets). The areas you look at are downloaded from
  tile.openstreetmap.org or tiles.maps.eox.at and kept on this computer for 30 days.
  Both stay off until you choose one.

### Edit locations

**Ctrl+G**, **Photos → Edit location on the map…** or the same entry in a photo's right-click
menu opens the location editor in a window of its own, laid out like digiKam's
geolocation editor: the map, a list of photos below it, and the position of the photo
you clicked at the right.

- **A window of its own**: move it beside the main window or to a second screen and
  go on looking through your photos in the main window, in any view. Its close
  button leaves the editor; minimised, it stays open with everything that waits.
  **Show the editor** in the main window's Location tab brings it back to the front.
- **Which photos**: the photos you selected before, and only those. One photo is
  listed alone; several (Ctrl+click or Shift+click in the filmstrip or grid) are
  the list; for all photos the filter shows, select them with **Ctrl+A** first.
  **Place…** on the map opens it with just the photos that have no position.
- **More photos, while it is open**: select them in the main window and press
  **Ctrl+G** again. They join the list, which stays in the folder's order.
- The window opens where you left it, with the size you gave it, also after the
  program was closed.
- **The other photos** the filter shows are faint dots on the editor's map, to find
  your way; while no photo of the list has a position, the map shows where they are.
- **The list** says for each photo whether it has a position: a pin, latitude,
  longitude and altitude, or **No position**, or that its format cannot take one.
- **Click a photo** in the list and the map goes to its place; double-click to go
  there close up. **Up** and **Down** walk the list, **Ctrl+click** and **Shift+click**
  select several rows, **Ctrl+A** all of them.
- **Give or correct a position**: drag the selected rows onto the map, drag a marker
  to the right place, right-click the map for **Place the selected photo here**, or
  type latitude, longitude and altitude at the right.
- **The bar above the map** holds what can be done to the picked rows: **Propose**
  and **Propose for all …** (see below), and the icons for **Copy**, **Paste** and
  **Remove coordinates**, which are also in a row's right-click menu.
- **Nothing is written until Apply.** A changed row turns blue and says **Changed,
  not applied**. Under the list, **Apply** writes the positions into the photo files,
  **Discard** puts the rows back to what the files say, and **Close** (or **Esc**, or
  the window's own close button) leaves the editor and asks first when positions
  still wait.

#### Positions from nearby photos

A camera needs a few minutes to find its position after it is switched on, so the
first photos of an outing often have none while the next ones do. The program can
propose their positions from the photos taken shortly before or after:

- **For one photo** (or the ones you selected): **Photos → Position → Propose from
  nearby photos…**, also in the right-click menus, or **Propose** in the Location tab
  and in the bar above the editor's map. The location editor opens if it is not open,
  with just these photos in its list; if it is open, they join its list.
- **For all photos of the editor's list that have none**: **Propose for all 12** in
  the bar above the editor's map.

- **Where a proposal comes from**: a photo the same camera took (same camera name and
  serial number) at most 10 minutes earlier or later, and whose position is in its
  file. With such a photo on both sides, the proposal is the place between the two,
  by the time taken; with one, that photo's position. Photos that have a position are
  never changed, and a proposal is never passed on to a further photo.
- **In the list** a proposed row is blue and its Status says, for example, **From
  DSC01234, 3 min later** or **Between DSC01240 and DSC01243**. A photo with no such
  photo near says **Nothing within 10 min**.
- **Which picture was it?** Pick a row (click, or **Up** and **Down**): at the right,
  under the photo itself, is the photo its position comes from, with its name, how
  much earlier or later it was taken, and its city when the file names one. On the
  map the pair shows together: the photo that gets the position in blue with a white
  ring, the photo it comes from in the usual colour. A copied position is on exactly
  the same spot, so the two are drawn side by side with an arrow, the earlier photo
  on the left. A place between two photos shows both, joined by a line.
- **Leave out** under that picture drops one proposal, **Take** brings it back. The
  button at the end of a proposal's row does the same, and so do the keys:
  **Backspace** leaves the picked row's proposal out, **Enter** takes it after all,
  and both go on to the next row that has a proposal. The rest is as with every
  position: nothing is written until **Apply**, and **Discard** drops all of them.
- **The time limit** is under **Preferences → Files → Positions from nearby photos:
  time limit** (1 to 120 minutes). Propose again after changing it.
- A position that already waits (typed, dragged or pasted) is left as it is. Once
  applied, a proposed position is a position like any other; the file does not say
  that it was estimated.

The rest of this section applies to the editor and to the ordinary map alike.
Positions are stored in the photo files themselves, where
digiKam, Lightroom, Windows and phones read them: in the EXIF GPS fields of JPEG, TIFF
and DNG files, in the XMP of a PNG, and in the `.xmp` sidecar of a camera RAW or
HEIC/HEIF file.

- **Give a position**: in the location editor, drag photos from its list onto the map
  and let go where they were taken. On either map, right-click the place and choose
  **Place the selected photo here**.
- **Correct a position**: in the location editor, drag the photo's marker to the right
  place; dragging a numbered marker moves all of its photos. Outside the editor a drag
  always moves the map, so no photo is moved by accident.
- **Copy and paste**: right-click a photo's thumbnail (under **Position**), or its
  marker, for **Copy coordinates**, **Paste coordinates** and **Remove coordinates**. Copying puts
  `52.5165, 13.3777` on the clipboard; pasting goes to every selected photo and
  understands what map programs and websites put there: decimal degrees, degrees with
  minutes and seconds, `geo:` addresses and map links. **Copy the coordinates of this
  place** in the map's right-click menu copies any point of the map.
- **Nothing is written at once.** A changed position shows in blue, on the map and as
  a blue pin in the filmstrip, and **N positions not applied yet** appears with
  **Apply** and **Discard**. Apply writes the positions into the photo files; Discard
  shows the photos where their files have them. Closing the window or opening another
  folder asks first, and photos with a waiting position cannot be moved to another
  folder.
- **The Location tab** of the right panel shows latitude, longitude and altitude of
  the selected photo, or of the selection when its photos share one position. Type
  other values and press **Enter**; a pair such as `52.5165, 13.3777` can go into the
  first field. **Copy**, **Paste** and **Remove** work as in the menus, and **Edit on
  the map…** opens the location editor for these photos.
- **Photos without a position**: the line in the map's bottom-left corner counts them,
  and **Place…** there opens the location editor with just those. The filter rule
  **GPS position is empty** shows them in every view.

Good to know:

- A photo that is moved loses its altitude: it belonged to the old place. Type the
  new one in the Location tab if you know it.
- Positions are shown and copied to six decimals of a degree, about a decimetre.
- A RAW file is never changed. Its position goes into the sidecar and replaces the
  camera's own for every program that reads sidecars; removing it there makes the
  camera's own position show again.
- WebP, GIF, BMP and similar formats have no place for a position. A photo whose EXIF
  data the viewer cannot change safely is left exactly as it was; a note and the
  Location tab name it and the reason.
- Everything else in the file stays as it is: the picture, the camera's own data, and
  other GPS fields such as time and direction.
- With **Save ratings, flags, keywords and positions in the photo files** switched off
  in the preferences, positions can be looked at but not changed.

## Filters and presets

A filter is a list of rules. All rules must match; several values within one rule
match any of them. Rating, flag, file type, and filename are rules like any metadata
field, so everything is shown and changed the same way. Every change applies at once.

### The filter bar

The folder view has a filter bar under the toolbar. **Filter** in the toolbar, or
**Ctrl+Shift+F**, hides and shows it. The bar never takes the keyboard: rating, flag,
and navigation keys keep working while you filter. From left to right:

- **On/off switch** (**Ctrl+L**, as in Lightroom) — off shows every photo and keeps the
  rules, so the filter can be switched back on.
- **Stars** — click a star for "at least that many"; click it again to remove the rule.
  The small menu before the stars changes the comparison (**= ≥ ≤ > < ≠**) or chooses
  **Unrated**.
- **Flags** — picked, unflagged, rejected.
- **Chips** — one per further rule, reading field, comparison, value (for example
  `ISO ≤ 800`). Click the comparison for the list of comparisons, the field or value for
  the rule's editor, and **×** to remove the rule. Right-click a chip to **pause** it: a
  paused rule stays in the filter, struck through, but is not applied.
- **+ Add** — opens the filter search.
- **Presets** — right next to **+ Add**: saved filters.
- On the right: how many photos match ("128 of 1,240") and **Clear**.

Text fields use **is**, **is not**, **contains**, **doesn't contain**, **has a value**,
**is empty** (the filename has the first four). Numbers (ISO, focal length, aperture,
shutter speed such as `1/250`, exposure compensation, width, height) use **= ≠ ≥ ≤ > <**
or **between**. The capture date uses **on**, **before**, **after**, **between**, and
**in the last N days**. Besides camera, lens, and exposure, rules can use keywords,
title, description, photographer, city, country, GPS location, flash, white balance,
exposure program, metering, serial numbers, and any EXIF, XMP, or IPTC tag the photos
contain.

A rule's editor offers what the folder actually contains:

- **Text** — the folder's values with their photo counts, to click or to search.
- **Numbers** — a range slider over the values that occur, with a bar per value showing
  how many photos have it. Handles snap to existing values; **between** has two handles,
  and a handle at the end of the scale leaves that side open. Typing a number works too.
- **Dates** — the years with photos, then the months of the chosen year, then the days
  of the chosen month, each with its count. Click one to select it; **Shift+click**
  extends the selection to a range. Quick choices (today, last 7 or 30 days, this year,
  last year) stay available. Dates can be typed as `2026-11-12` or `12.11.2026`.

### The filter search

**Ctrl+F** opens a search bar in the middle of the window, in every view, including
the photo view and fullscreen; **Esc** closes it. It shows the filter's rules as
tokens and offers, for what you type, matching values with their photo counts, field
names, and presets.

- Type `sony` and press **Enter** to add "Camera contains sony", or pick a listed value
  for an exact match. **Alt+Enter** adds the opposite ("is not", "doesn't contain").
- Type a comparison: `iso<=800`, `>=3` (stars), `shutter<1/250`.
- Choosing a field such as **Camera** lists its values; number, date, and rating fields
  open their rule's editor right in the search.
- **Left / Right** walk over the rules, so any one of them can be removed
  (**Backspace** or **Delete**), paused (**Space**), or edited (**Enter**) without
  touching the others. **Backspace** in the empty box removes the last rule.
- A preset is found by its name; **Turn filter off** and **Clear filter** are entries
  in the same list.

The photo view shows no filter controls. The position counter in the toolbar
(**12 / 37**) is the one place that counts the photos. While a filter hides photos it
is tinted and marked, and its tooltip names the filter and says of how many photos.

### Presets

**Presets**, next to **+ Add** in the filter bar, lists saved filters. **Picks**,
**Unrated**, **Rejected**, and **3 stars and up** are built in. Click a preset to apply
it. After you change the filter, the button shows the preset as modified, and the menu
offers **Update "name"**, **Revert to "name"**, and **Save current filter as preset…**
with a name box right in the menu. The pencil renames a preset and the bin removes it.

Built-in presets are part of the program. Removing or changing one only affects your
settings, and **Restore default presets** brings the originals back. **Import presets…**
and **Export presets…** read and write a file; when an imported preset has the name of
an existing one with other rules, you choose **Replace** or **Keep both**. Favorites
saved by earlier versions appear as presets.

**Preferences → System → Move settings to another computer** exports and imports preferences,
shortcuts, and presets together. Recent folders, the folders of the tree, the order
and the size of the thumbnails, the window's place, and ratings are not part of the
file. Before an import replaces the preferences, the current settings
are copied to `settings.before-import.json` beside the settings file.

### While culling

A photo that stops matching the filter because you rated or flagged it stays in view,
dimmed in the filmstrip, until you select another photo, so a slip of the finger can
be corrected. When a filter change hides the current photo, the selection moves to
the next shown photo rather than to the first one.

When no photo matches, the viewer says so and offers **Turn filter off** and, for each
rule that alone holds photos back, a button to pause that rule with the number of
photos it would bring back.

When a folder opens, the viewer reads in the background the metadata of every photo
it has not read before ("Reading metadata 120 of 1,240" in the filmstrip), and again
of photos that changed since; a filter used before that is done
fills its results and suggestions in as it goes. A photo without the
value never matches a positive rule (such as "Camera is …"), and does match an
exclusion (such as "Camera is not …").

## Languages and formats

The interface is available in English (built in) and German. Choose the language
under **Preferences → General → Language**; it applies as soon as the preferences are saved.
A file `lang\<code>.toml` beside `Photo Desk.exe` adds a language (on Linux in
`/usr/lib/photo-desk/lang`, on a Mac inside the app in `Contents/Resources/lang`): copy
`lang\en.toml`, translate the texts in quotes, and keep the `{placeholders}`. A text a
file leaves out is shown in English. Key names follow the language too (Ctrl is
shown as Strg in German); stored shortcuts, filters, and presets use internal names
and work in every language.

The language does not decide how dates and numbers are written. **Preferences →
General → Date format** and **Number format** follow the language by default ("As the
language: 28.11.2026") and can be set separately: dates as `2026-11-28`,
`28.11.2026`, `28/11/2026`, or `11/28/2026`, and numbers as `1,234.5`, `1.234,5`, or
`1 234,5`. So German texts can be combined with ISO dates, or English texts with
day-first dates. Dates can always be typed as `2026-11-28` or `28.11.2026`; a date
with slashes is read in the order of the chosen date format.

Not translated: values read from the photos (for example `landscape` or a flash
mode), the names of EXIF, XMP, and IPTC tags, rare technical error details, and the
entries the viewer registers in Explorer's right-click menu. The dialogs for choosing
files and folders come from the system and speak its language.

## Formats and loading behavior

The viewer supports JPEG, PNG, GIF, TIFF, WebP, BMP, ICO, PNM, TGA, DDS, QOI, PCX,
JPEG 2000, and supported Photoshop PSD composites, plus HEIC/HEIF, AVIF and camera RAW as
described below. On Windows, available imaging codecs handle further files. A recognized extension is not a promise that every encoding
variant or camera model can be decoded. JPEG 2000 color-space support and PSD
composite support are limited; PSB is not supported.

RAW support uses bundled LibRaw and its camera compatibility database. RAW files show
the camera's embedded JPEG preview at every stage, including fullscreen and 100%, so
the photo keeps the camera's own color and contrast and never changes look while you
browse or zoom. Many cameras embed a full-size preview; Photo Desk does not apply
Lightroom or other XMP develop settings. When a camera's preview is small, **Preferences
→ Files → Develop RAW sensor data when zooming past the camera preview** trades that
consistency for detail: zooming beyond the preview then shows LibRaw's neutral
development, which looks flatter than the camera rendering. The information panel's
**RAW rendering** row says which one is shown.

On Windows, the bundled libheif reads most HEIC/HEIF photos, for their right colours; Windows'
imaging codecs read the others when they are installed. **AVIF currently requires a
compatible Windows AV1 imaging codec**; the bundled libheif build does not provide an AV1
decoder. Keep the bundled codec DLLs with the application. On a Mac, macOS reads both formats, and on Linux the system's libheif,
which is installed together with Photo Desk. Compression variants and metadata availability can differ
between containers.

Previews are decoded at your screen's size, so Fit and Fill show a sharp photo without
a separate full-resolution pass. Like ImageGlass's image booster, the viewer decodes
the next two photos in your browsing direction and the previous one while you look at
the current photo, so stepping at a normal pace shows each photo sharp immediately
(a 24 MP JPEG takes about 0.1 s to prepare). When you flip faster than that, it shows
a cached small image first and refines it once you pause. Queued work is replaced by
the latest selection and late results for older selections are ignored. Full
resolution is decoded separately when you zoom in further. In the grid and the
filmstrip, a camera JPEG of 3 MB or more first shows the small picture stored in its
EXIF data, read from the first kilobytes of the file; the real thumbnail needs the
whole file and replaces it moments later. On a hard disk this is what makes a folder
of large camera photos appear at once: one screen of 24-megapixel thumbnails means
reading several hundred megabytes. Thumbnail and preview caches are bounded at
128 MiB and 320 MiB respectively; display textures and active
decoder buffers require additional memory.

The interface, scheduling, filtering, persistence, and rendering are Rust code.
LibRaw, libheif, Rust image decoders and the system's own readers (Windows Imaging Component,
ImageIO on a Mac) perform the image work.

A useful preview in under a second remains a target, not a guarantee for arbitrary
files or hardware. Large PNG/TIFF, progressive JPEG, full RAW development, unusual
compression, color conversion, slow drives, and large folders can take longer.

## Review data and settings

Ratings and flags are written into the photos as XMP, using the same fields as
Lightroom Classic: stars in `xmp:Rating` (0–5) and the flag in `xmpDM:pick` (1 pick,
0 none, −1 reject, as Lightroom Classic 13.2 and later write it), plus `xmpDM:good`
for Lightroom. JPEG, PNG, TIFF, and DNG files carry the XMP inside the file; camera RAW
and HEIC/HEIF files get an `.xmp` sidecar with the same name, which Lightroom, Bridge,
and Capture One read. Existing sidecars keep all their other content, such as Lightroom
develop settings. Only the XMP packet changes; image data and other metadata are
copied byte for byte, and the file is replaced atomically while keeping its creation
date (Linux has no way to set that one). Other formats (WebP, GIF, BMP, and so on) keep their review only in Photo Desk.
Turn this off under **Preferences → Files → Save ratings, flags, keywords and positions
in the photo files**.

Keywords are written to the same XMP packet. A photo always gets `dc:subject` (the
plain names, read by nearly every program), `lr:hierarchicalSubject` (Lightroom's tree,
`Parent|Child`) and `digiKam:TagsList` (`Parent/Child`). Where a photo already has
`MicrosoftPhoto:LastKeywordXMP`, `mediapro:CatalogSets`, `acdsee:categories` or IPTC
keywords, as photos tagged by digiKam do, or the EXIF field `XPKeywords` that Windows
Explorer's **Tags** write, those are kept in step; they are never added to a photo
that lacks them. A keyword found only in the IPTC block or only in Windows' field
counts as the photo's keyword and joins the others at the first change. Keywords already in a photo keep their place and spelling,
new ones are added at the end, and a change that changes nothing does not touch the
file. Unlike ratings, keywords have no second home in Photo Desk: they are in the
files or nowhere.

A photo is left untouched, with a note, when changing it could lose or contradict
something: metadata spread over several XMP blocks, a second place for keywords outside
the main packet, IPTC keywords in an unnamed character set, a TIFF that keeps keywords
in an IPTC block or in Windows' field, a name with a semicolon for a photo that has
Windows' field, or metadata that would outgrow what a JPEG can hold. The extra XMP
block that phones add for depth maps and motion photos is not in the way; it is copied
as it is.

A write-protected photo stays untouched as well. On a Mac that includes one that is locked
in the Finder and one whose permissions forbid deleting it, because saving puts a new
version of the photo in its place. Photo Desk says so and keeps the rating or flag itself.

The keyword lists are kept in `keywords.json` in the [settings folder](#settings-folder). They only
remember names for the tree and the type-ahead; deleting the file loses no keyword in
any photo.

When a folder opens, ratings and flags already stored in its files (for example by
Lightroom with "Automatically write changes into XMP") are read in the background and
shown in the filmstrip, panel, and filters. Each photo is read once, and what was read
is kept, also after Photo Desk closes: back in a folder, even after a restart, only
photos that changed since (the photo or its `.xmp` sidecar) are read again. A file that records no rating or flag does
not clear one kept by Photo Desk. Lightroom reads changed XMP after **Metadata → Read
Metadata from Files**.

Photo Desk also keeps an index in `reviews.json` in the settings folder for
fast filtering. Entries use absolute image paths. Ratings given before XMP saving existed stay in this index until a photo
is rated again. CSV export columns are `path`, `name`, `rating`, and `flag`.

What was read from the photos (details, keywords, and the ratings and flags in the
files) and their thumbnails are kept in `store` in the settings folder, per photo
folder, so a folder seen before is ready at once. A thumbnail is used only while its
photo is unchanged; a rating, keywords or a position that Photo Desk writes into a
photo keep its thumbnail. Deleting that folder is safe: both are then made again. It
holds at most 1 GB, about 35 KB per photo: when it is full, what was used least
recently goes first, folders outside the tree before those in it, and the preparing in
the background stops (the ring beside **Folders** shows an exclamation mark). **Preferences → Files** shows its size and can empty it; the
preparing then rests until Photo Desk starts again.

Preferences and filter presets are stored in
`settings.json` in the settings folder. Saves replace the JSON files atomically; damaged data is backed up
before replacement. Saving preferences never touches photo files.

### Settings folder

Everything Photo Desk keeps for itself is in one folder, which **Help → About Photo Desk**
names:

- Windows: `%LOCALAPPDATA%\Photo Desk`
- macOS: `~/Library/Application Support/Photo Desk`
- Linux: `~/.local/share/Photo Desk`, or `Photo Desk` in `$XDG_DATA_HOME` when that is set

The environment variable `PHOTO_DESK_DATA_DIR` names another folder, for instance to try
something without touching your settings. On a Mac and on Linux a window started that way is
separate from one that is open already; on Windows close that one first.

On a Mac, macOS keeps a small file of its own as well,
`~/Library/Preferences/io.github.norfila.photo-desk.plist`, with the size of the dialogs for
choosing files and the folders last chosen in them.

To remove Photo Desk on Windows, uninstall it in Windows' settings under Apps, or delete its
folder if you use the portable version. "Open with" entries you set up from the portable
version stay in the registry. On a Mac, move it from the Applications folder to the Trash. On
Linux, run `sudo apt remove photo-desk`. The settings folder stays
until you delete it too. Ratings, keywords and positions saved with your photos stay there.

## Keyboard

Defaults follow Lightroom Classic. Change any of them under **Preferences → Keyboard →
Change…** (or **Customize shortcuts…** in the **F1** list): click **+** and press
the new key, or click a key to remove it. A key already in use moves to the new
command. **Reset to Lightroom Classic defaults** restores everything.

On a Mac **⌘** takes the place of Ctrl and **⌥** that of Alt in this list.

| Key | Action |
| --- | --- |
| Left / Right, Home / End | Previous / next, first / last photo (on the map: of the open place) |
| E or Enter | Photo only |
| G / Shift+G | Thumbnail grid / one photo with the filmstrip |
| Up / Down, Page Up / Page Down | In the grid: a row, a screenful up or down |
| Page Up / Page Down | On the map: open the place before / after |
| Ctrl+B | Folder tree |
| C | Compare view (Left / Right: candidate; Up: make select; Down: swap) |
| Ctrl+Shift+S / Ctrl+Shift+M | Statistics / map |
| F | Fullscreen |
| F11 (Mac: ⌃⌘F) | Fullscreen with panels (keeps the current layout) |
| Esc | Back one step: stop the slideshow; leave fullscreen; from a photo opened on the map, back to the map; close the open place; leave statistics, map, compare, or the photo view |
| Z or Space | Toggle zoom between fit and 100% |
| Ctrl+= / Ctrl+− | Zoom in / out |
| Ctrl+0 / Ctrl+Alt+0 / Ctrl+1 | Fit / Fill / actual pixels |
| Ctrl+] / Ctrl+[ | Rotate clockwise / counterclockwise |
| I | Info overlay over the photo: set 1, set 2, off |
| Ctrl+I | Photo information |
| Ctrl+K | Keywords tab |
| Ctrl+G | Location editor (Up / Down: the list; Backspace / Enter: leave out or take a proposal; Esc: close) |
| Ctrl+Z | Undo the last keyword change |
| Tab | Hide or show panels |
| T or F10 | Always show the toolbar over the photo, or let it hide |
| Ctrl+Enter | Slideshow (pauses an animation) |
| 0–5 | Star rating; 0 clears it |
| Shift+0–5 | Rate and go to the next photo |
| ] / [ | Increase / decrease rating |
| P / X / U | Pick / reject / remove flag |
| Shift+P / Shift+X / Shift+U | Flag and go to the next photo |
| ` (backtick) | Toggle pick |
| Ctrl+Up / Ctrl+Down | Raise / lower flag |
| Ctrl+O / Ctrl+Shift+I | Open photos / folder (Ctrl+Shift+O also works) |
| Ctrl+A / Ctrl+D | Select all photos the filter shows / back to one photo |
| (none; assign one) | Copy to folder, move to folder, GPS badges on thumbnails, keywords under thumbnails, include subfolders |
| Ctrl+F | Add filter (the filter search) |
| Ctrl+Shift+F | Show or hide the filter bar |
| Ctrl+L | Switch the filter off or on |
| Ctrl+Shift+E | Export ratings and flags as CSV |
| Ctrl+, | Preferences |
| Ctrl+/ or F1 | Keyboard shortcuts |

On keyboards where `[`, `]`, or `=` need AltGr or Shift (such as German), those
characters still work as typed; you can also assign any other key in the editor. On a
Mac with a German keyboard the two keys for rotating (⌘] and ⌘[) cannot be typed; assign
others there.

## Build and verify the Rust application

### On Windows

Use 64-bit Windows 10/11 with Rust stable for the Microsoft (MSVC) toolchain, its
C++ build tools, and a Windows resource compiler (`rc.exe` or Zig). The GNU Rust
toolchain cannot build the window toolkit. Build dependencies are pinned in
`rust-viewer\Cargo.lock`.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-rust.ps1 -Test -Package
```

The default build uses the local Cargo dependency cache and does not download or
install toolchains. On a new development machine, install the toolchain yourself and
use `-Online` for the first Cargo dependency download. The build stages the portable
folder at `dist\Photo Desk` and optionally creates
`dist\photo-desk-<version>-windows-x64-portable.zip` and, if
[Inno Setup 6](https://jrsoftware.org/isinfo.php) is there, the installer beside it.
`setup.cmd` is a compatibility entry for an
explicit, hidden offline build, with failures recorded in the temporary build log.
`build.cmd` builds and packages Rust from a development terminal.

Native codec DLLs and their license texts come from `rust-viewer\assets\codecs`. See [Rust build notes](../rust-viewer/README.md) and
[native component notices](../rust-viewer/THIRD_PARTY_NOTICES.md) for dependencies and
redistribution details. The files are unsigned, and there is no automatic updater.

### On macOS and Linux

Use Rust stable, Python 3 and a C++ compiler: Xcode's command line tools on a Mac,
`build-essential`, `zlib1g-dev` and `curl` on Ubuntu and Debian. A Mac needs Rust for both
kinds of processor (`rustup target add aarch64-apple-darwin x86_64-apple-darwin`).

```sh
python3 scripts/package.py
```

It creates `dist/photo-desk-<version>-macos-universal.dmg` on a Mac and
`dist/photo-desk-<version>-linux-x64.deb` or `-arm64.deb` on Linux, and checks what is in
them. The first run downloads the source code of LibRaw and libjpeg-turbo and builds the RAW
library from it (`scripts/build-codecs.py`). Add `--online` when Cargo's packages are not on
the computer yet. On a Mac, `--trial FOLDER` makes an app with settings of its own instead,
which can be used beside an installed Photo Desk.

`cargo test --release` in `rust-viewer` runs the tests, once the RAW library is built.

### On GitHub

**Actions → Release files → Run workflow** builds the downloads for all systems from one
commit. It runs the tests on every system, tries the finished files there
(`scripts/try-app.py`) and puts them into a draft release with their checksums. The
pictures it takes of every view are attached to the run.

### Check photos

Verify local images using isolated review/settings data and capture the actual UI:

```powershell
& ".\dist\Photo Desk\Photo Desk.exe" --verify .\artifacts\my-check "D:\Photos\photo.jpg" "D:\Photos\photo.NEF"
& ".\dist\Photo Desk\Photo Desk.exe" --verify-codecs .\artifacts\my-codecs "D:\Photos\photo.jpg"
```

On a Mac the program is `Photo Desk.app/Contents/MacOS/photo-desk`, on Linux `photo-desk`.

`--verify` records screenshots, image availability, and viewing modes in the output
directory. `--verify-codecs` records thumbnail/preview decoding and metadata in
`codecs.json`. Neither mode registers file associations or uses the real review
database. Codec verification exits with an error when a supplied file fails.
