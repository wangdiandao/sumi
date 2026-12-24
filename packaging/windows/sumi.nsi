; Sumi Windows installer (NSIS 3.x), docs/release.md#installer-packaging.
;
; Built by `cargo run -p xtask -- dist`, which stages the files and passes:
;   VERSION          [workspace.package].version, e.g. 0.1.0 or 0.2.0-beta.1
;   VERSION_NUMERIC  MAJOR.MINOR.PATCH.0 for the version resource
;   ARCH             x64 | arm64
;   STAGE            directory holding sumi.exe and resources\
;   LICENSE_FILE     the Apache-2.0 license shown on the license page
;   OUTFILE          Sumi-<version>-windows-<arch>-setup.exe
;
; Per-user install (no elevation, matching "no privileged processes" in
; docs/architecture.md): %LOCALAPPDATA%\Programs\Sumi by default. The
; install directory is remembered, so the in-app updater's silent `/S` run
; upgrades the same directory and keeps the earlier component choices.
; Uninstalling removes only what the installer wrote: user documents and
; the user data directory (%APPDATA%\Sumi) are kept.

!macro REQUIRE NAME
  !ifndef ${NAME}
    !error "${NAME} is not defined; build with: cargo run -p xtask -- dist"
  !endif
!macroend
!insertmacro REQUIRE VERSION
!insertmacro REQUIRE VERSION_NUMERIC
!insertmacro REQUIRE ARCH
!insertmacro REQUIRE STAGE
!insertmacro REQUIRE LICENSE_FILE
!insertmacro REQUIRE OUTFILE

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "Sections.nsh"
!include "WinMessages.nsh"

!define APP_NAME "Sumi"
!define APP_EXE "sumi.exe"
!define PROG_ID "Sumi.Markdown"
!define REG_APP "Software\Sumi"
!define REG_UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Sumi"
!define REG_CLASSES "Software\Classes"

; Markdown extensions associated with Sumi (docs/design/workspace.md lists
; every extension edited as Markdown; generic text extensions such as
; .txt and .text are not claimed).
!macro FOR_EACH_EXTENSION MACRO
  !insertmacro ${MACRO} "md"
  !insertmacro ${MACRO} "markdown"
  !insertmacro ${MACRO} "mmd"
  !insertmacro ${MACRO} "mkd"
  !insertmacro ${MACRO} "mdwn"
  !insertmacro ${MACRO} "mdown"
  !insertmacro ${MACRO} "mdx"
  !insertmacro ${MACRO} "mdtxt"
  !insertmacro ${MACRO} "mdtext"
  !insertmacro ${MACRO} "rmd"
  !insertmacro ${MACRO} "rmarkdown"
  !insertmacro ${MACRO} "qmd"
!macroend

Name "${APP_NAME}"
OutFile "${OUTFILE}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "${REG_APP}" "InstallDir"
BrandingText "${APP_NAME} ${VERSION}"

VIProductVersion "${VERSION_NUMERIC}"
VIFileVersion "${VERSION_NUMERIC}"
VIAddVersionKey /LANG=0 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileDescription" "${APP_NAME} ${VERSION} Setup (${ARCH})"
VIAddVersionKey /LANG=0 "LegalCopyright" "Apache-2.0"

!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"

!insertmacro MUI_PAGE_LICENSE "${LICENSE_FILE}"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

LangString SEC_APP ${LANG_ENGLISH} "Sumi (required)"
LangString SEC_APP ${LANG_SIMPCHINESE} "Sumi（必需）"
LangString SEC_ASSOC ${LANG_ENGLISH} "Associate Markdown files"
LangString SEC_ASSOC ${LANG_SIMPCHINESE} "关联 Markdown 文件"
LangString SEC_PATH ${LANG_ENGLISH} "Add to PATH"
LangString SEC_PATH ${LANG_SIMPCHINESE} "添加到 PATH"
LangString DESC_APP ${LANG_ENGLISH} "The Sumi editor with its themes, fonts, dictionary and help."
LangString DESC_APP ${LANG_SIMPCHINESE} "Sumi 编辑器及其主题、字体、词典与帮助文档。"
LangString DESC_ASSOC ${LANG_ENGLISH} "Open .md, .markdown and other Markdown files with Sumi."
LangString DESC_ASSOC ${LANG_SIMPCHINESE} "使用 Sumi 打开 .md、.markdown 等 Markdown 文件。"
LangString DESC_PATH ${LANG_ENGLISH} "Run sumi file.md from a command prompt."
LangString DESC_PATH ${LANG_SIMPCHINESE} "可在命令行中运行 sumi file.md。"
LangString DOC_TYPE ${LANG_ENGLISH} "Markdown Document"
LangString DOC_TYPE ${LANG_SIMPCHINESE} "Markdown 文档"

; ---------------------------------------------------------------------------
; PATH editing. The user PATH is edited by PowerShell so values longer than
; NSIS_MAX_STRLEN are never truncated; the directory is passed through the
; SUMI_DIR environment variable to avoid quoting.

!macro EDIT_PATH ACTION
  InitPluginsDir
  File "/oname=$PLUGINSDIR\path.ps1" "${__FILEDIR__}\path.ps1"
  System::Call 'Kernel32::SetEnvironmentVariable(t "SUMI_DIR", t "$INSTDIR")i'
  nsExec::Exec 'powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\path.ps1" ${ACTION}'
  Pop $0
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=500
!macroend

; ---------------------------------------------------------------------------
; File associations (per user, HKCU\Software\Classes).

!macro ASSOCIATE EXT
  WriteRegStr HKCU "${REG_CLASSES}\.${EXT}\OpenWithProgids" "${PROG_ID}" ""
  WriteRegStr HKCU "${REG_CLASSES}\Applications\${APP_EXE}\SupportedTypes" ".${EXT}" ""
  ; Become the default only where the user has no handler of their own.
  ReadRegStr $0 HKCU "${REG_CLASSES}\.${EXT}" ""
  ${If} $0 == ""
    WriteRegStr HKCU "${REG_CLASSES}\.${EXT}" "" "${PROG_ID}"
  ${EndIf}
!macroend

!macro UNASSOCIATE EXT
  DeleteRegValue HKCU "${REG_CLASSES}\.${EXT}\OpenWithProgids" "${PROG_ID}"
  DeleteRegKey /ifempty HKCU "${REG_CLASSES}\.${EXT}\OpenWithProgids"
  ReadRegStr $0 HKCU "${REG_CLASSES}\.${EXT}" ""
  ${If} $0 == "${PROG_ID}"
    DeleteRegValue HKCU "${REG_CLASSES}\.${EXT}" ""
  ${EndIf}
  DeleteRegKey /ifempty HKCU "${REG_CLASSES}\.${EXT}"
!macroend

!macro REGISTER_ASSOCIATIONS
  WriteRegStr HKCU "${REG_CLASSES}\${PROG_ID}" "" "$(DOC_TYPE)"
  WriteRegStr HKCU "${REG_CLASSES}\${PROG_ID}\DefaultIcon" "" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${REG_CLASSES}\${PROG_ID}\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'
  WriteRegStr HKCU "${REG_CLASSES}\Applications\${APP_EXE}" "FriendlyAppName" "${APP_NAME}"
  WriteRegStr HKCU "${REG_CLASSES}\Applications\${APP_EXE}\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'
  !insertmacro FOR_EACH_EXTENSION ASSOCIATE
  WriteRegDWORD HKCU "${REG_APP}" "Associations" 1
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro REMOVE_ASSOCIATIONS
  !insertmacro FOR_EACH_EXTENSION UNASSOCIATE
  DeleteRegKey HKCU "${REG_CLASSES}\${PROG_ID}"
  DeleteRegKey HKCU "${REG_CLASSES}\Applications\${APP_EXE}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

; ---------------------------------------------------------------------------
; Sections.

Section "$(SEC_APP)" SecApp
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; `resources` is replaced on every update (only when upgrading, so a
  ; folder of that name in a directory chosen for a first install is kept).
  ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
    RMDir /r "$INSTDIR\resources"
  ${EndIf}
  File "${STAGE}\${APP_EXE}"
  File /r "${STAGE}\resources"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortCut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"

  WriteRegStr HKCU "${REG_APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${REG_UNINSTALL}" "Publisher" "Sumi contributors"
  WriteRegStr HKCU "${REG_UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${REG_UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${REG_UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "NoRepair" 1
SectionEnd

Section "$(SEC_ASSOC)" SecAssoc
  !insertmacro REGISTER_ASSOCIATIONS
SectionEnd

Section "$(SEC_PATH)" SecPath
  !insertmacro EDIT_PATH add
  WriteRegDWORD HKCU "${REG_APP}" "Path" 1
SectionEnd

; Runs last: undoes an optional component that was deselected on upgrade.
Section "-Finish"
  ${IfNot} ${SectionIsSelected} ${SecAssoc}
    ReadRegDWORD $1 HKCU "${REG_APP}" "Associations"
    ${If} $1 == 1
      !insertmacro REMOVE_ASSOCIATIONS
    ${EndIf}
    WriteRegDWORD HKCU "${REG_APP}" "Associations" 0
  ${EndIf}
  ${IfNot} ${SectionIsSelected} ${SecPath}
    ReadRegDWORD $1 HKCU "${REG_APP}" "Path"
    ${If} $1 == 1
      !insertmacro EDIT_PATH remove
    ${EndIf}
    WriteRegDWORD HKCU "${REG_APP}" "Path" 0
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "$(DESC_APP)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAssoc} "$(DESC_ASSOC)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPath} "$(DESC_PATH)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  ; An upgrade (including the updater's silent run) keeps earlier choices;
  ; a first install selects both optional components.
  ClearErrors
  ReadRegDWORD $0 HKCU "${REG_APP}" "Associations"
  ${IfNot} ${Errors}
  ${AndIf} $0 == 0
    !insertmacro UnselectSection ${SecAssoc}
  ${EndIf}
  ClearErrors
  ReadRegDWORD $0 HKCU "${REG_APP}" "Path"
  ${IfNot} ${Errors}
  ${AndIf} $0 == 0
    !insertmacro UnselectSection ${SecPath}
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------------------
; Uninstaller: removes only installed files and registry entries. User
; documents and %APPDATA%\Sumi are kept; the install directory itself is
; removed only when nothing else is left in it.

Section "Uninstall"
  ReadRegDWORD $1 HKCU "${REG_APP}" "Path"
  ${If} $1 == 1
    !insertmacro EDIT_PATH remove
  ${EndIf}
  !insertmacro REMOVE_ASSOCIATIONS

  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$INSTDIR\${APP_EXE}"
  RMDir /r "$INSTDIR\resources"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "${REG_UNINSTALL}"
  DeleteRegKey HKCU "${REG_APP}"
SectionEnd
