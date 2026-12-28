WORDBYTES
=========

Read German books and build your vocabulary as you go.

WordBytes is a local app for Linux (x86_64) that runs on your own computer.
Read German books page by page, look up words, and keep track of the words you
want to learn. No account, no cloud, and no installation needed.

Requirements: an x86_64 Linux desktop with glibc 2.35 or newer (for example
Ubuntu 22.04 or newer, or Debian 12 or newer) and a web browser. The release is
built and tested on Ubuntu 22.04.

WHAT YOU CAN DO
---------------

- Read TXT, Markdown, and EPUB books, or paste your own text.
- Click any word to see its meaning, add your own notes, and mark it as
  Unknown, Learning, Known, or Ignored.
- Adjust the typeface, text size, spacing, and colors, or use dark mode and
  Focus mode for a cleaner page.
- Hear a word or page aloud with the Read aloud button, if your desktop has
  speech voices installed.
- See the most useful unknown words across your books in the Study List.
- Watch local video or audio files in the Player. Click words in the
  subtitles to see their meanings.
- Track your progress in Statistics, and switch the interface between English
  and German in Settings.

Word forms such as Häuser and Haus are matched automatically.

DOWNLOAD AND START
------------------

1. Download the Linux file WordBytes-v...-linux-x86_64.tar.gz from the Releases
   page (or the CI artifact).
2. Extract the whole archive into a folder you can write to, for example:

       mkdir -p ~/Applications
       tar -xzf WordBytes-v...-linux-x86_64.tar.gz -C ~/Applications

   Keep all files and folders together. Avoid installing into a root-owned
   folder such as /opt; WordBytes then falls back to your user data folder,
   explained below.
3. Open a terminal in the extracted folder and start the app:

       cd ~/Applications/WordBytes-v...-linux-x86_64
       ./wordbytes

4. Your browser opens at http://localhost:8787/. If it does not, type that
   address into your browser yourself.
5. Keep the terminal open while you use WordBytes. Press Ctrl+C in that
   terminal to close the app.

On a headless machine, inside WSL, or if no browser opener is available, run:

    ./wordbytes --no-open

and open http://localhost:8787/ in a browser yourself.

READING
-------

1. Open Library and import a book.
2. Click any word to see its meaning or change its status:
   - Unknown: you do not know it yet.
   - Learning: you are studying it now.
   - Known: you already know it.
   - Ignored: you do not want to study it (for example, a name).
3. Use Vocabulary and Study List to review your words.

Unknown words are shown in blue and learning words in amber. Known and ignored
words look normal. Focus mode hides these colors.

PLAYER
------

1. Open Player in the top menu.
2. Choose a video or audio file from your computer.
3. Add a subtitle file (SRT or VTT) to get clickable words. For an MKV video,
   you can also pick subtitles that are already inside the file.
4. Optionally add a second subtitle file to show as a translation. WordBytes
   displays it as written; it does not translate it for you.
5. Click any word in the subtitles to see its meaning or change its status.

Files you open in the Player are not uploaded or saved. You choose them again
each time you open the page. Playback depends on your browser's support for the
video/audio format; on some distributions you may need additional GStreamer
codecs (for example the "bad" or "ugly" plugin sets).

YOUR DATA
---------

When you extract WordBytes into a folder you can write to, everything is stored
in one file in the app folder:

    data/wordbytes.db

If the app folder is read-only, WordBytes automatically uses your Linux user
data folder instead:

    ${XDG_DATA_HOME:-$HOME/.local/share}/wordbytes/wordbytes.db

The starter vocabulary is copied there automatically on first start.

Back up your data
    In WordBytes, open Settings and choose Download backup. You can also copy
    the wordbytes.db file while the app is closed.

Update to a newer version
    Extract the new version into a new folder. If your old data was stored in
    the app folder, copy old data/wordbytes.db into the new version's data
    folder. If it was stored in your user data folder, it stays there and is
    picked up automatically. Keep the other files from the new version.

Start fresh
    Close WordBytes and delete wordbytes.db from the data location above. A
    clean database is created the next time you start the app.

IF SOMETHING DOES NOT WORK
--------------------------

- The browser did not open: open http://localhost:8787/ yourself, or start the
  app with ./wordbytes --no-open.
- The page will not load: another program may be using port 8787. Run:
      ./wordbytes --port 8788
  Then open http://localhost:8788/ in your browser.
- Permission denied when starting: restore the executable bit with:
      chmod +x wordbytes
  For the bundled lemmatizer, use:
      chmod -R u+x lemmatizer/python/bin
- Read aloud has no voices: install your distribution's speech-dispatcher and
  speech voices, and check that your browser exposes them.
- To close WordBytes, press Ctrl+C in the terminal window that started it.
  Closing the browser tab does not close the app.

PRIVACY
-------

WordBytes runs only on your computer and listens only on 127.0.0.1. Your books
and vocabulary are not uploaded anywhere, and there is no account or tracking.
Dictionary and translation links open in your browser only when you click them.

WordBytes is free and open source under the MIT License. See the LICENSE file
in the release folder for details.
