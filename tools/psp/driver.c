/* Runs effects in the original Paint Shop Pro 7.
 *
 *   driver.exe psp.exe image.bmp jobs.txt log.txt
 *
 * Every line of jobs.txt is "output.bmp COMMAND [CONTROL=VALUE ...]". COMMAND is
 * the number of a menu entry. For commands with a dialog, CONTROL is the number
 * of an input field, or "?" to list them. Each job starts from the original image, which is
 * overwritten in the process.
 *
 * It moves the mouse, so run it on a virtual display: see run.sh. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>

enum { SAVE = 57603, UNDO = 57643, EDIT = 1029 };

static DWORD process;
static HWND found;
static const char *wanted_class, *wanted_title;

static BOOL CALLBACK match(HWND h, LPARAM unused) {
    DWORD owner;
    char name[100], title[200];
    GetWindowThreadProcessId(h, &owner);
    if (owner != process || !IsWindowVisible(h)) return TRUE;
    GetClassNameA(h, name, sizeof name);
    GetWindowTextA(h, title, sizeof title);
    if (strncmp(name, wanted_class, strlen(wanted_class))) return TRUE;
    if (*wanted_title ? strncmp(title, wanted_title, strlen(wanted_title)) != 0 : *title != 0) return TRUE;
    found = h;
    return FALSE;
}

static HWND find(const char *name, const char *title) {
    found = NULL;
    wanted_class = name;
    wanted_title = title;
    EnumWindows(match, 0);
    return found;
}

/* A dialog that blocks the main window, whatever its title is. */
static BOOL CALLBACK match_modal(HWND h, LPARAM except) {
    DWORD owner;
    char name[100], title[200];
    GetWindowThreadProcessId(h, &owner);
    GetClassNameA(h, name, sizeof name);
    GetWindowTextA(h, title, sizeof title);
    if (owner != process || !IsWindowVisible(h) || strcmp(name, "#32770")) return TRUE;
    if (!IsWindowEnabled(h) || !strncmp(title, "Tool Options", 12)) return TRUE;
    found = h;
    return FALSE;
}
static HWND modal(void) {
    found = NULL;
    EnumWindows(match_modal, 0);
    return found;
}

/* Input fields are nested inside of custom controls. */
static BOOL CALLBACK match_id(HWND h, LPARAM id) {
    if (GetDlgCtrlID(h) != id) return TRUE;
    found = h;
    return FALSE;
}
static HWND control(HWND dialog, int id) {
    found = NULL;
    EnumChildWindows(dialog, match_id, id);
    return found;
}

static BOOL CALLBACK list(HWND h, LPARAM unused) {
    char name[100], text[200];
    GetClassNameA(h, name, sizeof name);
    SendMessageA(h, WM_GETTEXT, sizeof text, (LPARAM)text);
    printf("    %d %s '%s'%s\n", GetDlgCtrlID(h), name, text, IsWindowVisible(h) ? "" : " (hidden)");
    return TRUE;
}

static ULONGLONG written(const char *path) {
    WIN32_FILE_ATTRIBUTE_DATA d;
    if (!GetFileAttributesExA(path, GetFileExInfoStandard, &d)) return 0;
    return (ULONGLONG)d.ftLastWriteTime.dwHighDateTime << 32 | d.ftLastWriteTime.dwLowDateTime;
}

/* A real click, as posted messages are ignored in some places. */
static void click(HWND h, int x, int y) {
    RECT r;
    GetWindowRect(h, &r);
    SetForegroundWindow(GetAncestor(h, GA_ROOT));
    SetCursorPos(r.left + x, r.top + y);
    Sleep(100);
    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
    Sleep(50);
    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
}

/* Waits until the main window accepts input again. */
static int settle(HWND main, int ms) {
    DWORD_PTR result;
    for (int t = 0; t < ms; t += 50) {
        if (IsWindowEnabled(main) && !modal() &&
            SendMessageTimeoutA(main, WM_NULL, 0, 0, SMTO_NORMAL, 1000, &result))
            return 1;
        Sleep(50);
    }
    return 0;
}

static int run(HWND main, char *line) {
    char *output = strtok(line, " \r\n"), *word = strtok(NULL, " \r\n");
    if (!output || !word) return 1;
    int command = atoi(word);
    printf("%s: %d\n", output, command);
    PostMessageA(main, WM_COMMAND, command, 0);
    word = strtok(NULL, " \r\n");
    if (word) {
        HWND dialog = NULL;
        for (int t = 0; t < 100 && !(dialog = modal()); t++) Sleep(50);
        if (!dialog) return printf("  no dialog\n"), 0;
        Sleep(200);
        for (; word; word = strtok(NULL, " \r\n")) {
            char *value = strchr(word, '=');
            if (!value) { /* "?" lists what the dialog contains */
                EnumChildWindows(dialog, list, 0);
                continue;
            }
            *value++ = 0;
            int id = atoi(word);
            HWND field = control(dialog, id);
            char name[100] = "";
            if (field) GetClassNameA(field, name, sizeof name);
            if (field && strncmp(name, "Edit", 5)) field = control(field, EDIT);
            if (!field) return printf("  no control %d\n", id), 0;
            HWND parent = GetParent(field);
            SendMessageA(field, WM_SETFOCUS, 0, 0);
            SendMessageA(field, WM_SETTEXT, 0, (LPARAM)value);
            SendMessageA(parent, WM_COMMAND, MAKEWPARAM(EDIT, EN_CHANGE), (LPARAM)field);
            SendMessageA(parent, WM_COMMAND, MAKEWPARAM(EDIT, EN_KILLFOCUS), (LPARAM)field);
            char now[50] = "";
            SendMessageA(field, WM_GETTEXT, sizeof now, (LPARAM)now);
            printf("  %d = %s\n", id, now);
        }
        Sleep(500);
        SetWindowPos(dialog, HWND_TOP, 100, 100, 0, 0, SWP_NOSIZE);
        Sleep(100);
        click(control(dialog, IDOK), 10, 8);
        for (int t = 0; t < 400 && IsWindow(dialog) && IsWindowVisible(dialog); t++) Sleep(50);
    } else {
        Sleep(100);
    }
    return settle(main, 20000) ? 1 : (printf("  still busy\n"), 0);
}

int main(int argc, char **argv) {
    STARTUPINFOA start = {sizeof start};
    PROCESS_INFORMATION info;
    char line[1000];
    if (argc != 5) return 2;
    const char *image = argv[2];
    freopen(argv[4], "w", stdout);
    setvbuf(stdout, NULL, _IONBF, 0);
    FILE *jobs = fopen(argv[3], "r");
    sprintf(line, "\"%s\" \"%s\"", argv[1], image);
    if (!jobs || !CreateProcessA(NULL, line, NULL, NULL, FALSE, 0, NULL, NULL, &start, &info))
        return printf("failed: cannot start\n"), 1;
    process = info.dwProcessId;

    HWND main = NULL, splash;
    char title[300] = "";
    const char *file = strrchr(image, '\\') + 1;
    for (int t = 0; t < 300; t++, Sleep(100)) {
        main = find("Afx:", "Jasc Paint Shop Pro");
        if (main) GetWindowTextA(main, title, sizeof title);
        if (strstr(title, file)) break;
    }
    /* The evaluation notice comes up after the image. Its Start button is part of
     * a picture. */
    for (int t = 0; t < 100 && !(splash = find("Afx:", "")); t++) Sleep(50);
    for (int t = 0; t < 10 && splash; t++, splash = find("Afx:", "")) {
        click(splash, 190, 344);
        Sleep(500);
    }
    SetWindowPos(main, HWND_TOP, 0, 0, 1000, 700, 0);
    int ok = strstr(title, file) && settle(main, 5000);
    printf("%s, notice %s\n", ok ? "ready" : "failed: not ready", find("Afx:", "") ? "open" : "closed");

    while (ok && fgets(line, sizeof line, jobs)) {
        char output[500] = "";
        sscanf(line, "%499s", output);
        if (!*output) continue;
        ULONGLONG before = written(image);
        ok = run(main, line);
        if (ok) {
            for (int t = 0; t < 60 && written(image) == before; t++) {
                /* Ignored as long as the effect is being applied. */
                if (t % 10 == 0) PostMessageA(main, WM_COMMAND, SAVE, 0);
                Sleep(50);
                HWND question = modal();
                if (question) {
                    GetWindowTextA(question, title, sizeof title);
                    printf("  question '%s'\n", title);
                    EnumChildWindows(question, list, 0);
                    ok = 0;
                    break;
                }
            }
            ok = ok && settle(main, 5000) && written(image) != before && CopyFileA(image, output, FALSE);
        }
        if (!ok) {
            GetWindowTextA(main, title, sizeof title);
            printf("failed: '%s', enabled %d\n", title, IsWindowEnabled(main));
        }
        for (int t = 0; t < 40 && !ok; t++) {
            HWND q = modal();
            if (!q) break;
            PostMessageA(q, WM_COMMAND, IDCANCEL, 0);
            Sleep(250);
        }
        PostMessageA(main, WM_COMMAND, UNDO, 0);
        Sleep(100);
        ok = settle(main, 5000);
    }
    TerminateProcess(info.hProcess, 0);
    printf("done\n");
    return !ok;
}
