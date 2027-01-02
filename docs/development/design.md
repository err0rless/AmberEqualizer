# Screen design

Only the principles come from the recent design of the iPhone (Liquid Glass). No fonts, icons or pictures by Apple are used. Lengths are in units before scaling.

## Principles

- **The sound is the content.** On the Sound page, the spectrum and the curve fill the window, and the controls float on top.
- **Glass is only for what floats:** the bottom bar, the panels and buttons of the Sound page, menus, dialogs, toasts and a handle that is being held. Groups inside pages are opaque gray.
- **Orange is only for what is on, and for the one main button of a place.** Everything else differs by the brightness of gray.
- **Red (`ALARM`) is only for a muted microphone,** because nobody hears the user then. The button that ends it is bright (`Emphasis::Bright`), as orange would be lost on red.
- **What is off says so first.** See [Off, not working, muted](#off-not-working-muted).
- **What is used often takes one click from any page.** The switches of the equalizer and the noise removal, the output and the microphone are in the bottom bar.
- **Motion only shows what came from where.** It never makes the user wait.

## Layout

| Place | Contents |
| --- | --- |
| Bottom bar | Microphone on the left, tabs in the middle, output on the right. The same on every page |
| Sound | Presets on the left, name and undo at the top, the selected point and the loudness at the bottom. The graph continues behind the panels |
| Other pages | One centered column, at most 720 wide. Below a large title come the name of a group (`caption`), the group (`group`) and its explanation (`footnote`) |

The default window is 1180×780, the smallest 980×640. The bar covers the lowest 80 (`chrome::COVERED`) of a page, so pages scroll further by as much.

| File | Contents |
| --- | --- |
| [theme.rs](../../crates/eq-gui/src/theme.rs) | Colors, fonts, corner radii |
| [widgets.rs](../../crates/eq-gui/src/ui/widgets.rs) | Buttons, switches, sliders, lists |
| [page.rs](../../crates/eq-gui/src/ui/page.rs) | The column of a page, groups, rows, notices |
| [chrome.rs](../../crates/eq-gui/src/ui/chrome.rs) | The bottom bar |
| [menus.rs](../../crates/eq-gui/src/ui/menus.rs) | Menus, and buttons that choose one of several |
| [tray.rs](../../crates/eq-gui/src/ui/tray.rs) | The menu of the icon in the notification area |
| [logo.rs](../../crates/eq-gui/src/logo.rs) | The name of the app and the four logos. Uses PNG files that [render-logos.sh](../../scripts/render-logos.sh) drew from the SVG files in `assets/logo` for each icon size. Up to 64 px it is the simple picture (`-small`), above that the glass one (`-large`) |
| [icons.rs](../../crates/eq-gui/src/ui/icons.rs) | Icons, drawn by hand on a grid of 16 |
| [glass.rs](../../crates/eq-gui/src/ui/glass.rs) | Glass |
| [motion.rs](../../crates/eq-gui/src/ui/motion.rs) | Motion |
| [clicks.rs](../../crates/eq-gui/src/ui/clicks.rs) | Double clicks |

## Off, not working, muted

The first line of an end of the bottom bar (`chrome::end`) is the device while everything works. Otherwise it is what doesn't, and the device comes second.

| State | Looks |
| --- | --- |
| Off | The icon is an empty ring. On the Sound page the curve and its small picture in the list turn gray, the line below the title says that the original sound is heard, and 'Turn on equalizer' takes the place of 'Hear original', which would have nothing to compare. No banner, as the graph would jump each time somebody compares with Space |
| A game without automatic switching | Its card is darker and its contents are faint, but still work. Only the switch that turns it on again stays clear |
| Not working | Yellow (`WARNING`) |
| Muted | Red flows out of the icon over the whole end, and 'Unmute' takes the place of the switch (`chrome::Alarm`). The card on the Mic page is red, too |

Small text on the red glass has the color `ON_ALARM`. The test `text_stays_readable_on_an_alarm` checks it.

## Messages

A message (`Toast`) looks like an end of the bottom bar: an icon in a circle, what has happened in a few words, below it what that means, and 'Undo' at the end. Without a second line it is lower. It fits beside the title of every page, so keep both lines short. Longer ones wrap. It stays for 6 seconds, counted from when the window can be seen.

| Message | Circle |
| --- | --- |
| Done, or about something (`done`, `new`) | Gray, with a check mark or the icon of what it is about |
| Something is on now (`lit`), like the preset of a game | Orange |
| A problem (`problem`) | Yellow (`WARNING`). The second line is the reason or what the user can do |

## Glass

- `glass::capture` blurs what has been drawn of the window so far, and every `glass::panel` after it shows its part. For menus, dialogs and toasts, `motion::emerge` captures once more, so don't call it yourself.
- **Text must stay readable.** What shines through has a maximum brightness (`Look::limit`). The test `text_stays_readable_on_glass` checks with the real shader that `MUTED` has 4.5:1 and `TEXT` 7:1 on white and on orange. Run it after changing a `Look` or a gray.
- A handle that is being held and a moving tab are a `glass::lens`. They appear and vanish by strength, not by opacity. Blending by opacity would show the texts and lines below twice.
- Every capture copies the whole window. Don't capture often within one screen. It costs nothing while the window isn't redrawn.
- Every window has a `Glass` of its own. The menu of the tray puts its panel on a picture of the screen (`glass::put_on`).
- Without shaders, glass becomes an opaque surface of the same shape.

## Motion

Everything is a spring. If the target changes on the way, it keeps its speed, so nothing has to wait for an end.

| Spring | Used for |
| --- | --- |
| `SMOOTH` | Pages, curves, the height of groups |
| `SNAPPY` | The mark of a selection, sliders, points |
| `LIVELY` | Dialogs, menus, toasts |
| `QUICK` | Reactions to the pointer, things that vanish |

- **Only the picture moves** (`motion::moved`). The place to click is at its final position from the first frame.
- What is being held follows the hand exactly (`motion::glide`).
- Show dialogs, menus and toasts with `motion::emerge`. Once they are no longer drawn, they return to where they came from, however they were closed. For things like pages, `motion::leave` keeps the last picture. What is vanishing takes no clicks.
- When the height of a dialog changes, its top stays in place and it grows downwards. If it stayed centered, what is under the pointer would move away.
- Once the distance is too small to see, it jumps to the target and stops redrawing. If you add motion, add it to the test `everything_comes_to_rest`.
- If animations are turned off in Windows, everything changes at once. This works by itself as long as you only use the functions of `motion`.

## Controls

- Give every control a name for screen readers. Tests find it by this name too. The switch of a row is named 'Use: <title>', in Korean '<title> 사용'.
- New controls call `focus_ring`. It shows the keyboard focus and scrolls to what the bottom bar covers. The text fields of egui don't show it themselves, so call it for them too.
- Orange is the curve of the preset. The light one (`HEARD`) is what is heard if the correction for the headphones comes on top.
- The numbers in the graph don't overlap the curves. The scale steps aside (`aside`), and frequencies that would overlap are left out. On the color of the curve they get a little brighter (`shade`).
- What floats first claims its area with `Sense::click_and_drag`. Otherwise clicks pass through to what is behind.
- Draw scrolling lists with `endless`. The rows on the side where there is more fade out. When the pointer enters, the scroll bar shows this instead, so all rows that aren't cut off become clear.
- After a click on a preset, the list doesn't scroll until the pointer leaves it. Otherwise the next click at the same place would choose another preset.
- Check for a double click with `double_clicked`. egui also counts two quick clicks at different places.
- Some users double-click everything. If the first click makes something appear, vanish or move, the second click at the same place is ignored (`clicks::ignore_late`). The height of pages and dialogs and choices in menus are covered automatically. If a button changes while the height stays the same, call `clicks::note_change`.
- Names of devices and programs can be of any length. Use `whole_on_hover` for a name that can be cut off, and `noted_choice` for words that a name must not push out.

You can look at a change right away by [drawing without a window](build-and-test.md#drawing-without-a-window).
