# Falcon Photo Viewer

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

Falcon is a free, open-source photo viewer and culling app built for the step between the memory card and the editor: going through thousands of frames and choosing which to keep. You can open a folder, step through RAW + JPEG bursts at the speed they were shot, see a whole shoot at once as tiles in the Library view, check focus at 1:1, rate, flag and compare frames, then take your picks to Lightroom, Capture One or the web.

I am a photographer and a designer, and I built Falcon for my own shoots. This page serves as both the README and the notes behind the design decisions.

**Windows 10 and 11 · Apple Silicon Macs · [Download](https://github.com/HWu0101/falcon-photo-viewer/releases)**

![Falcon workflow: open a folder, see the whole shoot, fly through bursts, check focus at 1:1, rate and hand off.](docs/images/falcon-workflow.png)

[Watch the video on YouTube](https://youtu.be/8WgWWsSTLuU).

## Contents

- [Why I built it](#why-i-built-it)
- [Design principles](#design-principles)
- [Design in practice](#design-in-practice)
- [The glass interface](#the-glass-interface)
- [The Library and folders](#the-library-and-folders)
- [What Falcon is not](#what-falcon-is-not)
- [The icon](#the-icon)
- [How it was made](#how-it-was-made)
- [Download and first launch](#download-and-first-launch)
- [Requirements](#requirements)
- [Supported files](#supported-files)
- [Keys](#keys)
- [Building from source](#building-from-source)
- [Credits and licence](#credits-and-licence)

## Why I built it

My camera, a Canon EOS R5 Mark II, shoots 30 frames a second. One second of a bird taking off gives me thirty photos, and a day's shoot is thousands. Looking through them ought to be the quick part of the job, and it wasn't.

None of the photo viewers I tried could keep up. Hold down the arrow key and they stall on a loading screen or a black frame, so a burst that took two seconds to shoot takes much longer to review. Most also show a RAW file and its JPEG as two separate pictures, forcing you to judge every moment twice.

Before starting on my own tool, I studied the viewers that already existed. None of them got the interaction design, the speed on large high-resolution bursts, and behaving the same way on Windows and Mac right together. Once I checked that a native build was realistic, I decided to make a new viewer.

The first prototype was a web app built with React. It was nowhere near fast enough for culling, so the whole app was rebuilt in Rust, which runs natively and can use every processor core and the graphics card.

## Design principles

Six ideas shaped every decision in Falcon.

**1. Speed is the product.**
A culling tool that makes you wait has failed at its one job. Every change is measured: time to the first photo, decode times, frame pacing. Anything that makes browsing hesitate is treated as a defect, not a nuisance.

**2. The photo is sacred.**
Selection, hover and rejection appear around the photo as borders, glows and lifts, never as a tint over it, because you can't judge colour through a coloured overlay. Unmarked photos carry no extra border, since putting an outline on every thumbnail makes neighbouring frames look slightly larger than the active one. Colour is managed end to end, from each photo's embedded profile to your monitor's own profile, and that includes the colours of the interface itself.

**3. Culling is thinking, not clicking.**
Choosing between near-identical frames takes looking and reflection. Falcon never moves on for you: there is no auto-advance after a rating and no slideshow timer. An independent design review recommended auto-advance as its top change, since many culling apps work that way. I turned it down, because the extra keystroke was never the real cost; breaking your concentration is. Instead, Falcon shows each preview at once, needs only one key for each judgement, and leaves the pace to you.

**4. Designed for people who think visually.**
Photographers, like designers, think with their eyes. No feature in Falcon hides behind a keyboard shortcut alone. Every action is in the right-click menu, which also shows its key. Panels shrink to a small visible button instead of disappearing, so there is always a way back.

**5. Folders, not a catalogue.**
There is no import step and no library database to maintain. Falcon opens the folders already on your drive, and remembers your sort order and your place when you come back. If you sort a folder of 2,000 photos or more by Date taken, Falcon keeps a small `falcon.cache` file beside the photos so it opens in that order at once next time. It holds only numbers, and Falcon removes it when you go back to Name order.

**6. Quiet and consistent.**
In a photo viewer, the photograph is the only content that matters. Version 2.0 replaces flat opaque bars with see-through glass and soft edges so the image stays the main thing on screen and is not closed in by bars. Every surface still follows one set of material, spacing and motion rules across Windows and Mac. Motion stays restrained and can be switched off, and nothing is allowed to compete with your photographs.

## Design in practice

### Bursts play like video

Hold the arrow key and Falcon moves through the folder at a sustained 30 frames per second in Turbo mode, matching my camera's shutter rate. A burst plays back as motion: a wingbeat or a sprinter's stride unfolds on screen, and you stop on the exact frame you want. Settings go up to 120 frames per second, as fast as your hardware allows.

The decision behind it is simple: never decode a 45-megapixel file just to show it for a thirtieth of a second. While you move, Falcon shows screen-sized frames prepared dozens of photos ahead in the direction you are going. Because forward browsing is the usual case, Falcon prepares frames ahead before filling behind, yet whatever you are doing right now always comes first: step backwards and it stops preparing the frames ahead and loads the one behind you first. The moment you stop, the current photo sharpens to full resolution, and the frames on either side are prepared sharp too so stepping back and forth around a moment stays instant.

### RAW and JPEG are one photo

Many cameras save each shot twice: a RAW file and a finished JPEG or HEIC. Falcon treats the pair as one photograph everywhere. It is one frame in the filmstrip whichever file you opened, and ratings, flags, copying and deleting act on both files together. Compared with a viewer that lists both files, you have half as many images to look through, and your judgement belongs to the photograph rather than to one of its files.

You browse on the camera's finished image and switch to the RAW with one click to see it developed, including Fujifilm X-Trans files. The switch names the real format of the finished file, such as JPG, HEIC or PNG. When a RAW has no usable finished image, it says Preview, because that is what you are looking at.

### A huge folder opens on the photo you clicked

Double-click one photo in a folder of ten thousand and Falcon puts that photo on screen first, before it has finished reading the rest of the folder. You can zoom and pan straight away while the filmstrip and the rest of the folder fill in behind it. In a test reopening an 11,831-file RAW + JPEG folder, the 45-megapixel photo was on screen about 0.7 seconds after launch.

Falcon lists a folder without opening every photo inside it. It starts from file names and checks a photo's real format from its first bytes when you open it. RAW and JPEG files are paired by name without opening the RAWs. Very large TIFF, PNG and JPEG files open through smaller copies or parts of the file first, showing a less sharp picture at once, not a blank screen, while the full picture loads. The photo you are looking at always comes first, and all other background work gives way to it.

### iPhone photos at full speed

A 48-megapixel iPhone HEIC is built from dozens of compressed tiles, and a folder of them can make a computer very slow. On Windows, Falcon reads the HEIC file itself and sends each tile to the graphics card's own video decoder, then assembles the tiles and converts the colour on the graphics card too.

On my NVIDIA desktop, holding the arrow key for 12 seconds through 100 iPhone HEICs prepared all 100 frames, where Windows' own software decoding prepared 11. A sharp frame arrived in a third of a second instead of 0.84 seconds. Hardware decoding isn't limited to NVIDIA: it uses whatever HEVC video decoder the graphics driver provides, and Falcon checks folder by folder that it is really serving your photos before relying on it. On a Mac, HEIC opens natively through Apple's own image framework.

### Compare two frames

Press **C**, or drag a filmstrip thumbnail upward, to put two frames side by side. Zoom and pan stay linked across both halves so you can inspect the same eye in both at once. Pin the frame you like, then step through the other frames beside it. Your rating goes to whichever half you are focused on.

### Also included

- **Focus check in one click.** Click a photo to see true 1:1 at that point. The badge says **Focus 1:1** only when you are really looking at full-resolution pixels.
- **One-key judgements.** Rate, pick and reject with single keys, and undo anything, including deletes and moves. Multi-selection with Ctrl or Shift works the same way in both the photo view and the Library, and the menu says exactly how many frames an action will touch ("Reject 40").
- **Review panel.** Filter by picks, rejects or rated shots, with a larger preview on hover. It opens pinned by default because an overlay sits on top and feels like the layer you are controlling.
- **Passing your picks on.** Copy picks as untouched originals, move rejects aside, or export JPG or PNG copies, resized, converted to sRGB and watermarked.
- **Immersive mode.** Press **F** and the interface disappears, leaving no bars at all. Move to a corner and the rating controls appear.
- **Safe with your originals.** Falcon never re-encodes your photos. Deletes go to the Recycle Bin or Trash with Undo. On Windows, SD cards, USB sticks, network drives and photos stored only in OneDrive cannot use the Recycle Bin, so Falcon asks first. Your ratings are saved safely beside the photos.
- **Ready for location work.** Eco mode, used on battery by default, makes a laptop's battery last longer and switches glass quality to Efficient automatically. Photos that live only in OneDrive aren't downloaded just because you scrolled past them, and cloud folders are only read when you click them so nothing downloads silently in the background.
- **At home on a Mac.** The native menu bar and full screen, trackpad pinch to zoom, Falcon as Finder's default viewer, and the same glass interface and title bar as Windows.

## The glass interface

### Why glass, and why soft edges

In a photo viewer, the photo is the most important thing on screen. Transparent glass, drawn on the graphics card from whatever really lies behind it, gives the photograph more room and emphasis and makes viewing feel more immersive than framing it inside solid bars.

Instead of stopping at a hard border, the photo and thumbnails pass underneath the title bar, the filmstrip and the grid and fade out with a soft edge. That same soft fade stays in place even when no photo sits behind a bar, so the interface keeps one consistent, immersive look rather than shifting as you move around. Scrollable panels like Settings use the same soft fade at both top and bottom instead of a sharp cut, and icons carry softened edges to match. In full screen, there are no bars at all.

### Staying readable over any photo

Transparency only helps if text and buttons stay legible over bright skies and busy textures. When a bright area of a photo sits behind the top of the window, even near pure white, the title bar and small glass buttons gradually darken so labels and icons keep their contrast, without getting so dark that they feel heavy or draw a hard line across the image.

For larger panels, dialogs and menus, brightness contrast alone is not enough because complex photo detail behind text makes it hard to read. Those surfaces use a more heavily frosted glass, tuned to their role, while sharing one consistent material across the app so dialogs and panels look alike. The active blue accent was tuned to a purer, lighter blue so lit icons stay readable, and right-click menus respond to hover immediately without unnecessary animation.

If you prefer the earlier flat, solid grey bars and panels, **Settings → Display → Look** still includes it as a theme called **Legacy blur** beside the default **New glass**. Underneath it, **Glass quality** offers **Full** or **Efficient**. Efficient draws the same glass with less graphics work and is used by default in Balanced and Eco speed modes.

### The Simple view and the corner pills

In the earlier look, floating info cards sat over the image. In version 2.0, the info panel has three views: **Simple**, **Standard** and **Full**.

I designed the Simple view to cut down distraction while putting the horizontal width of a computer screen to better use, keeping the controls you use most on screen. In the new look, Simple sits as a slim glass pill in one bottom corner with flag, reject and star ratings, plus the file name and main exposure values on a single line whenever there is room. A second pill in the other bottom corner holds the JPG / RAW switch and zoom. Standard and Full open the panel with more or all of the photo's details, and **Settings → Display → Floating panels** lets you choose **Hidden**, **Minimised** or **On**.

Floating panels sit at even distances from the window edges and the filmstrip. Outside Settings, extra explanations on panels such as the speed panel are shown when you hover, not printed on the panel itself, so the interface stays clean.

### Knowing where you are in the title bar

The title bar shows the path of your open folder as a row of folder names, each with its own menu, alongside the current photo's file name and the counts of picks and rejects. Long folder and file names are shortened with an ellipsis so they never push those counts off the edge of the window, and the Library button stays in the same spot when you switch views.

## The Library and folders

### Seeing the whole shoot at once

Stepping through photos one by one works well for bursts, but when a shoot runs to thousands of frames you often want to see everything at once and go through larger tiles, which makes reviewing and culling quick. The **Library** view displays the photos in your open folder and any folders inside it as one scrolling page of tiles. Because a primary view should never depend on remembering a shortcut, it has its own wider button right in the title bar.

Tiles come in **Small**, **Medium** and **Large** (on a 3840-pixel-wide display at 150% scaling, that fits 26, 13 and 7 columns), and **Ctrl + mouse wheel** resizes them one column at a time all the way down to two columns across. Allowing tiles to grow that large works well in practice: each tile needs more detail, yet far fewer images fit on screen at once, so fewer thumbnails have to be prepared immediately.

Side margins stay minimal and fixed while the tiles adapt to the window width, rather than wasting screen area on wide black borders. Each tile shows the photograph itself along with stars, flags and rejects, leaving filenames and format labels out of the way until you hover.

Library tiles and thumbnails share one small picture per photo in memory. While a sharper tile loads, Falcon stretches that smaller picture first instead of flashing a blank black box, and keeps loaded thumbnails in memory for the session so scrolling back doesn't force them to reload.

Switching views keeps your place: clicking a tile opens that photo in the photo view, and going back to the Library shows that same photo, not the top of the list. The Library only starts at the top when you open a folder directly from the Folders panel.

### Folder by folder, merged or by date

A typical photo archive holds a full year of shoots, in one folder for each event with folders by camera or day inside it. By default, the Library groups photos one folder level deep, so opening a year shows events and opening an event shows its subfolders. You can browse **folder by folder** or **merged** into one list, and the switch sits where you can reach it from both the Library and the photo view. Merging only combines the current level and what lies inside it. In folder-by-folder mode, crossing from one folder into the next (say from `100CANON` to `101CANON`) shows a brief notice; in merged mode it stays quiet so mixed-camera shoots don't keep interrupting you. Picks and exports stay in separate groups so smaller watermarked exports don't show up as duplicates beside your picks.

You can also view the Library by date as a **timeline** grouped by days, months and years, and control both the sort order and its direction. Filename order works for most cameras but not every shoot; date sorting helps when folders use day-first dates such as `ddmmyyyy` in Australia, and sorting by a folder's latest photo instead of its earliest brings recently edited folders to the top. The timeline reads photo dates rather than trying to work out dates from folder names, because every photographer names folders differently.

### The Folders panel and pinned folders

The **Folders** panel opens from the title bar, shows your folder tree with small preview thumbnails, and completely replaces the old Open Image / Open Folder menu (and the old full-screen folder view, which the Library now covers).

You can pin any folder so your regular folders stay listed beneath a divider where they are always easy to reach. Panel thumbnails stay in memory instead of reloading from black every time you open the panel. You can collapse an open folder to see the rest of the folders at that level without scrolling past long trees, an empty folder leaves the tree in place so you can click the folder next to it, and clicking outside closes the panel just like Settings. When you are scrolled down inside the Library, clicking the floating glass folder heading jumps you back to the top of that folder.

## What Falcon is not

Falcon is built for one workflow, viewing and culling, and deliberately leaves the rest to other tools.

- **Not a photo editor.** Crop, exposure and white balance belong in your editor. Rotation is the only change Falcon can make to a file, and only when you choose to apply it.
- **Not a catalogue.** The Library view looks across the folders inside the folder you opened, directly from disk. There is still no import step, no database, no keyword search and no face search.
- **A narrow export.** Copies are JPG or PNG in sRGB, for sharing. There is no print module and no upload.
- **SDR only.** There is no HDR display output.
- **No screen-reader support yet.**

## The icon

<img src="falcon/native/assets/icons/app-256.png" alt="Falcon's app icon" width="128">

The icon grew out of my own abstract drawings. I set the rules first: one to three simple shapes, recognisable at 16 pixels in a taskbar or Dock, and a palette of blues. I took passages from my own pencil drawings, reworked them into clean shapes and refined the mark through several revisions in Figma until it held up at taskbar size.

## How it was made

I am the designer, and AI agents were the engineers: mainly Anthropic's Claude, and later OpenAI's Codex, working under my direction. I made every decision about how Falcon looks, how it behaves and what it includes. I judged each build on real shoots and fed back with annotated screenshots and logs from my own laptop and a MacBook tester.

The work ran in rounds: a written plan, the build, independent reviews by other agents, then verification. Riskier changes were cross-checked between Claude and Codex. Speed claims require a measurement, and bug fixes start from a test that fails. I reviewed the design against Nielsen's and Norman's usability principles, and against my own rules, such as "culling is thinking" above.

| When | Milestone |
|---|---|
| 2 July 2026 | The Rust engine replaces the web prototype; development history begins |
| July | Burst browsing, the folder grid, rotation saved to files, and the start of the Mac version |
| 27 July | Per-display colour management |
| 5 August | iPhone HEIC decoding on the graphics card's video decoder |
| 2 September | Windows and Mac merge into one codebase |
| 9 September | Version 1.0.0 |
| October | Version 1.0.11 with the final icon, released as open source |
| 29 October 2026 | Version 1.1.0 |
| 15 November 2026 | Version 1.1.2 |
| December 2026 | Version 2.0.0 with the new glass look and the Library view |

The private development history holds about 3,000 commits, and the test suite runs about 5,000 automated tests.

## Download and first launch

Download Falcon from [Releases](https://github.com/HWu0101/falcon-photo-viewer/releases). Each release includes the packages, their checksums and the matching source. The packages contain the app together with its licence and rebuild documents; keep those with the app.

Falcon is free, so it doesn't use paid code signing. Windows builds are unsigned, and Mac builds have a free ad-hoc signature without Apple notarization, so your system will ask you to confirm the first launch:

- **Windows:** extract the package to the folder where you want to keep Falcon and open `Falcon.exe`. If SmartScreen blocks it, choose **More info → Run anyway**. To open photos with Falcon from Explorer, go to **Settings → File associations → Add to Open With**, then right-click a photo → **Open with** → Falcon → **Always**.
  **To update:** close Falcon, then extract the new zip into the folder that *contains* your existing `Falcon Photo Viewer` folder and let it replace the files. Extract All suggests a new, versioned folder by default; change the destination to that parent folder, not to `Falcon Photo Viewer` itself. If you prefer to keep the new version somewhere else, open it and choose **Update** when prompted so your photos open in the new version.
- **macOS:** move `Falcon.app` to Applications and open it. If macOS blocks it, open **System Settings → Privacy & Security**, choose **Open Anyway** for Falcon and confirm. macOS remembers this choice. See [Apple's instructions](https://support.apple.com/en-ie/102445).
  **To update:** replace `Falcon.app` in Applications with the new copy rather than keeping both, because with two copies macOS decides which one opens your photos. Open the new version once (approving **Open Anyway** if asked) before double-clicking photos.

Keep your system's security checks switched on; work computers may not allow these exceptions. The checksum confirms the download is intact, but it is not a publisher's signature.

## Requirements

- **Windows 10 or 11, 64-bit.** One portable app with no installer. Integrated graphics work. NVIDIA acceleration is used automatically when a compatible nvJPEG runtime is installed; CPU decoding works without it. HEIC photos need Microsoft's HEIF Image Extensions.
- **macOS 12 or later on Apple Silicon.** HEIC works out of the box.

## Supported files

| Kind | Formats |
|---|---|
| Camera JPEG | JPEG |
| RAW | CR3, CR2, CRW, NEF, NRW, ARW, SR2, RAF, RW2, DNG, ORF, PEF, SRW, IIQ, 3FR, X3F, MRW, ERF |
| Phone | HEIC |
| Other images | PNG and APNG, TIFF, WebP, JPEG XL, BMP, GIF (animated) |

RAW decoding uses [rawler](https://github.com/dnglab/dnglab), so support can vary by camera model.

## Keys

| Key | Action |
|---|---|
| **←** / **→** or mouse wheel | Previous or next photo; hold to play a burst |
| Click | Zoom to 1:1 at that point; click again to fit |
| **1–5**, **0** | Rate; press the same number again to clear it |
| **P** / **X** / **U** | Pick, reject, unmark |
| **N** | Next unrated photo |
| **C** | Compare two photos |
| **S** | Review panel |
| **F** | Immersive mode |
| **Ctrl + mouse wheel** | Resize tiles in the Library view, one column at a time |
| **Ctrl+Z** (**⌘Z** on a Mac) | Undo, including deletes and moves |

Almost every key can be changed in Settings, and every action is also in the right-click menu.

## Building from source

Full instructions are in [BUILDING.md](BUILDING.md). In short:

```bash
cd falcon
cargo build --locked --release --bin falcon
cargo test --locked --workspace
```

rustup installs the pinned Rust toolchain (1.96.0) automatically. Windows builds also need the Visual Studio C++ Build Tools and the Windows SDK; Mac builds need Xcode.

The interface is built with [Slint](https://slint.dev) on wgpu: DirectX 12 or Vulkan on Windows, Metal on Mac. Decoding, colour and graphics work live in Falcon's own crates. NVIDIA nvJPEG and DirectX hardware HEVC decoding are optional accelerators detected at runtime, with fallbacks that need no NVIDIA software; CUDA and HEVC software decoders are not bundled. The build uses modified copies of seven libraries. These include winit for windowing, jpeg-decoder and zune-jpeg for images, and the FemtoVG renderer. The other three are Slint's window backend (i-slint-backend-winit), its FemtoVG renderer (i-slint-renderer-femtovg), and the graphics hardware abstraction library (wgpu-hal).
Private camera test files are not included, and the tests say when they skip those checks.

The detailed technical guide and architecture diagrams are in [logic.md](logic.md).

## Credits and licence

Designed by Hancheng Wu. Developed with assistance from Claude and Codex.
Copyright 2026 Hancheng Wu and contributors.

Falcon's original project material is licensed under [Apache-2.0](LICENSE). Dependencies keep their own terms; see [NOTICE](NOTICE), [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) and the corresponding source materials. RAW development uses rawler under LGPL-2.1, and [REBUILDING.md](REBUILDING.md) explains how to modify that library and rebuild the app. The Slint badge above is part of the chosen toolkit attribution route. This software is based in part on the work of the Independent JPEG Group.

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). This repository contains reviewed source snapshots. Private development history, personal photographs and internal conversation records are not published.
