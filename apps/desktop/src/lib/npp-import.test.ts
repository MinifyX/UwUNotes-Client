import { describe, expect, it } from 'vitest';
import { activeThemePath, parseSession, parseShortcuts, parseStylers } from './npp-import';

describe('Notepad++ theme', () => {
  const STYLERS = `<NotepadPlus>
    <LexerStyles>
      <LexerType name="cpp">
        <WordsStyle name="INSTRUCTION WORD" fgColor="DFC47D" bgColor="3F3F3F" />
        <WordsStyle name="STRING" fgColor="CC9393" />
        <WordsStyle name="COMMENT LINE" fgColor="7F9F7F" />
      </LexerType>
      <LexerType name="html"><WordsStyle name="TAG" fgColor="E3CEAB" /></LexerType>
    </LexerStyles>
    <GlobalStyles>
      <WidgetStyle name="Default Style" fgColor="DCDCCC" bgColor="3F3F3F" />
      <WidgetStyle name="Caret colour" fgColor="8FAF9F" />
      <WidgetStyle name="Selected text colour" bgColor="nope" />
    </GlobalStyles>
  </NotepadPlus>`;

  it('maps global and syntax colours onto theme tokens', () => {
    const theme = parseStylers(STYLERS, 'Zenburn');
    expect(theme).toEqual({
      name: 'Zenburn',
      dark: true,
      values: {
        '--uwu-ink': '#dcdccc',
        '--uwu-deep': '#3f3f3f',
        '--uwu-code-cursor': '#8faf9f',
        '--uwu-code-keyword': '#dfc47d',
        '--uwu-code-string': '#cc9393',
        '--uwu-code-comment': '#7f9f7f',
        '--uwu-code-tag': '#e3ceab',
      },
    });
  });

  it('knows light from dark and the active theme file', () => {
    const light = parseStylers(
      '<a><WidgetStyle name="Default Style" fgColor="000000" bgColor="FFFFFF" /></a>',
      'x',
    );
    expect(light?.dark).toBe(false);
    expect(
      activeThemePath(
        '<NotepadPlus><GUIConfigs><GuiConfig name="stylerTheme" path="C:\\t\\Dark.xml" /></GUIConfigs></NotepadPlus>',
      ),
    ).toBe('C:\\t\\Dark.xml');
    expect(parseStylers('<a/>', 'x')).toBeNull();
  });
});

describe('Notepad++ macros', () => {
  const SHORTCUTS = `<NotepadPlus>
    <InternalCommands><Shortcut id="41001" Ctrl="yes" Alt="no" Shift="no" Key="78" /></InternalCommands>
    <Macros>
      <Macro name="Semikolon" Ctrl="yes" Alt="no" Shift="yes" Key="75">
        <Action type="0" message="2314" wParam="0" lParam="0" sParam="" />
        <Action type="1" message="2170" wParam="0" lParam="0" sParam=";" />
        <Action type="0" message="2300" wParam="0" lParam="0" sParam="" />
      </Macro>
      <Macro name="Next TODO" Ctrl="yes" Alt="no" Shift="no" Key="83">
        <Action type="3" message="1700" wParam="0" lParam="0" sParam="" />
        <Action type="3" message="1601" wParam="0" lParam="0" sParam="TODO\\d+" />
        <Action type="3" message="1625" wParam="0" lParam="2" sParam="" />
        <Action type="3" message="1702" wParam="0" lParam="514" sParam="" />
        <Action type="3" message="1701" wParam="0" lParam="1" sParam="" />
      </Macro>
      <Macro name="Alle ersetzen" Ctrl="no" Alt="no" Shift="no" Key="0">
        <Action type="3" message="1700" wParam="0" lParam="0" sParam="" />
        <Action type="3" message="1601" wParam="0" lParam="0" sParam="a" />
        <Action type="3" message="1701" wParam="0" lParam="1609" sParam="" />
      </Macro>
      <Macro name="Menü" Ctrl="no" Alt="no" Shift="no" Key="0">
        <Action type="2" message="42001" wParam="0" lParam="0" sParam="" />
      </Macro>
    </Macros>
  </NotepadPlus>`;

  it('turns recorded keys and searches into steps', () => {
    const result = parseShortcuts(SHORTCUTS);
    expect(result.macros).toEqual([
      {
        name: 'Semikolon',
        shortcut: 'Ctrl+Shift+KeyK',
        steps: [
          { kind: 'editor', name: 'cursorLineEnd' },
          { kind: 'input', text: ';' },
          { kind: 'editor', name: 'cursorLineDown' },
        ],
      },
      {
        name: 'Next TODO',
        // Ctrl+S is saving here; the macro comes over without a key.
        shortcut: null,
        steps: [
          {
            kind: 'find',
            query: 'TODO\\d+',
            regex: true,
            caseSensitive: true,
            wholeWord: false,
            back: false,
          },
        ],
      },
    ]);
    expect(result.skippedMacros).toEqual(['Alle ersetzen', 'Menü']);
    expect(result.remappedKeys).toBe(1);
  });
});

describe('Notepad++ session', () => {
  it('splits files on disk from unsaved notes', () => {
    const session = parseSession(`<NotepadPlus><Session activeView="0">
      <mainView activeIndex="0">
        <File filename="C:\\cfg\\sw01.cfg" backupFilePath="" />
        <File filename="new 3" backupFilePath="C:\\AppData\\Notepad++\\backup\\new 3@2026-12-01_101010" />
        <File filename="new 4" backupFilePath="" />
      </mainView>
      <subView activeIndex="0"><File filename="/home/a/notes.txt" backupFilePath="" /></subView>
    </Session></NotepadPlus>`);
    expect(session).toEqual({
      files: ['C:\\cfg\\sw01.cfg', '/home/a/notes.txt'],
      backups: ['C:\\AppData\\Notepad++\\backup\\new 3@2026-12-01_101010'],
    });
  });
});
