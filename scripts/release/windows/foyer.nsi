; Per-user installer for Foyer (no administrator rights). Built by
; scripts/release/package_windows_installer.sh with -DVERSION, -DEXE, -DREADME and -DOUT.
;
; It installs under %LOCALAPPDATA%\Programs\Foyer, a folder the user can write, because the
; in-app updater replaces aether-foyer.exe in place. Uninstalling removes only what it installed;
; settings, projects and retained update copies are left alone.

Unicode true
!ifndef VERSION
  !error "pass -DVERSION=x.y.z"
!endif
!ifndef EXE
  !error "pass -DEXE=<path to aether-foyer.exe>"
!endif
!ifndef README
  !error "pass -DREADME=<path to README.md>"
!endif
!ifndef OUT
  !error "pass -DOUT=<installer path>"
!endif

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Foyer"

Name "Foyer"
OutFile "${OUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Foyer"
InstallDirRegKey HKCU "Software\Foyer" "InstallDir"
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!define MUI_FINISHPAGE_RUN "$INSTDIR\aether-foyer.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open Foyer"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Foyer"
  SetOutPath "$INSTDIR"
  File "/oname=aether-foyer.exe" "${EXE}"
  File "/oname=README.md" "${README}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortCut "$SMPROGRAMS\Foyer.lnk" "$INSTDIR\aether-foyer.exe"
  WriteRegStr HKCU "Software\Foyer" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Foyer"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "AETHER"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\aether-foyer.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\Foyer.lnk"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\Foyer"
SectionEnd
