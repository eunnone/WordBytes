WORDBYTES
=========

Read German books and build your vocabulary as you go.

WordBytes is a small Windows app that runs on your own computer. Read German
books page by page, look up words, and keep track of the words you want to
learn. No account and no installation needed.

WHAT YOU CAN DO
---------------

- Read TXT, Markdown, and EPUB books, or paste your own text.
- Click any word to see its meaning, add your own notes, and mark it as
  Unknown, Learning, Known, or Ignored.
- Adjust the typeface, text size, spacing, and colors, or use dark mode and
  Focus mode for a cleaner page.
- Hear a word or page aloud with the Read aloud button.
- See the most useful unknown words across your books in the Study List.
- Watch local video or audio files in the Player. Click words in the
  subtitles to see their meanings.
- Track your progress in Statistics, and switch the interface between English
  and German in Settings.

Word forms such as Häuser and Haus are matched automatically.

DOWNLOAD AND START
------------------

1. Download the latest WordBytes-...-windows.zip file from the Releases page.
2. Extract the whole zip folder somewhere convenient, for example
   Documents\WordBytes. Keep all files and folders together.
3. Double-click wordbytes.exe.
4. Your browser opens at http://localhost:8787/. If it does not, type that
   address into your browser yourself.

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
each time you open the page.

YOUR DATA
---------

Everything is stored in one file in the app folder:

    data\wordbytes.db

Back up your data
    In WordBytes, open Settings and choose Download backup. You can also copy
    data\wordbytes.db while the app is closed.

Update to a newer version
    Extract the new version into a new folder, then copy your old
    data\wordbytes.db into its data folder. Keep the other files from the new
    version.

Start fresh
    Close WordBytes and delete data\wordbytes.db. A clean database is created
    the next time you start the app.

IF SOMETHING DOES NOT WORK
--------------------------

- The browser did not open: open http://localhost:8787/ yourself.
- The page will not load: another program may be using port 8787. Open a
  Command Prompt in the WordBytes folder and run:
      wordbytes.exe --port 8788
  Then open http://localhost:8788/ in your browser.
- Windows shows a security warning: WordBytes is not signed with a paid
  Windows certificate. Click More info and then Run anyway if you downloaded
  it from the official Releases page.
- To close WordBytes, close the WordBytes window or the Command Prompt window.
  Closing the browser tab does not close the app.

PRIVACY
-------

WordBytes runs only on your computer. Your books and vocabulary are not
uploaded anywhere, and there is no account or tracking. Dictionary and
translation links open in your browser only when you click them.

WordBytes is free and open source under the MIT License. See the LICENSE file
in the release folder for details.
