Unicode true
RequestExecutionLevel user
!if "$%CAELUM_INSTALLER_SMOKE%" == "true"
SetCompressor zlib
!else
SetCompressor /SOLID lzma
SetCompressorDictSize 32
!endif
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Caelum"
!define PREVIEW "Software\Microsoft\Windows\CurrentVersion\Uninstall\CaelumNative"
Name "Caelum"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Caelum"
Icon "..\assets\icons\icon.ico"
UninstallIcon "..\assets\icons\icon.ico"
ShowInstDetails show
ShowUninstDetails show
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Caelum"
VIAddVersionKey "FileDescription" "Caelum setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Caelum contributors"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var Portable
Var Existing
Var Preview
Var UpdatePID
Var SessionLock
Function .onInit
  SetShellVarContext current
  SetRegView 64
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Caelum needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  StrCpy $Portable 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/PORTABLE" $1
  ${IfNot} ${Errors}
    StrCpy $Portable 1
    Return
  ${EndIf}
  ; Tauri stored the install location in quotes.
  ReadRegStr $Existing HKCU "${UNINSTALL}" "InstallLocation"
  StrCpy $0 $Existing 1
  StrCpy $1 $Existing 1 -1
  ${If} $0 == '"'
  ${AndIf} $1 == '"'
    StrCpy $Existing $Existing -1 1
  ${EndIf}
  ${GetParameters} $0
  ${GetOptions} $0 "/UPDATEPID=" $UpdatePID
  ${If} $UpdatePID != ""
    ; /D is the running executable's directory. Never redirect an in-app
    ; upgrade to a different registration or create a second installation.
    ${If} $Existing != $INSTDIR
    ${OrIfNot} ${FileExists} "$INSTDIR\caelum-native.install"
      SetErrorLevel 2
      Abort
    ${EndIf}
    System::Call 'kernel32::OpenProcess(i 0x100000, i 0, i $UpdatePID) p.r1 ?e'
    Pop $2
    ${If} $1 P<> 0
      System::Call 'kernel32::WaitForSingleObject(p r1, i 60000) i.r2'
      System::Call 'kernel32::CloseHandle(p r1)'
      ${If} $2 != 0
        SetErrorLevel 2
        Abort
      ${EndIf}
    ${ElseIf} $2 != 87
      ; ERROR_INVALID_PARAMETER means the parent has already exited.
      SetErrorLevel 2
      Abort
    ${EndIf}
    ; Exclude a concurrent desktop launch throughout replacement. The
    ; verified installer runs from data\updates\pending.
    System::Call 'kernel32::CreateFileW(w "$EXEDIR\..\..\native.lock", i 0xC0000000, i 0, p 0, i 3, i 0, p 0) p.r1'
    ${If} $1 P= -1
      SetErrorLevel 2
      Abort
    ${EndIf}
    StrCpy $SessionLock $1
  ${EndIf}
  ReadRegStr $Preview HKCU "${PREVIEW}" "InstallLocation"
  ${If} $Existing == ""
    StrCpy $Existing $Preview
  ${EndIf}
  ${If} $Existing != ""
    StrCpy $INSTDIR $Existing
  ${EndIf}
FunctionEnd

Section "Caelum" Main
  ; A registered upgrade stays in place. Other destinations must be empty.
  ${If} $Portable == 0
  ${AndIf} $Existing != ""
    ${If} $INSTDIR != $Existing
      MessageBox MB_ICONSTOP "Choose your existing Caelum installation to upgrade." /SD IDOK
      SetErrorLevel 2
      Abort
    ${EndIf}
    ${If} ${FileExists} "$INSTDIR\caelum-native.install"
      Goto directory_ok
    ${EndIf}
    ReadRegStr $0 HKCU "${UNINSTALL}" "MainBinaryName"
    ${If} $0 == "caelum-desktop.exe"
    ${AndIf} ${FileExists} "$INSTDIR\caelum-desktop.exe"
    ${AndIf} ${FileExists} "$INSTDIR\uninstall.exe"
      Goto directory_ok
    ${EndIf}
  ${EndIf}
  FindFirst $0 $1 "$INSTDIR\*"
  ${DoWhile} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
      FindClose $0
      MessageBox MB_ICONSTOP "Choose an empty directory or your existing Caelum installation." /SD IDOK
      SetErrorLevel 2
      Abort
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0
  directory_ok:
  SetOutPath "$INSTDIR"
  ClearErrors
  File /r "${STAGE}\*"
  ${If} ${Errors}
    MessageBox MB_ICONSTOP "Could not copy Caelum files. Close Caelum and run setup again." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  ; Retire a separate preview through its own package file list.
  ${If} $Portable == 0
  ${AndIf} $Preview != ""
  ${AndIf} $Preview != $INSTDIR
    SetOutPath "$TEMP"
    ${If} ${FileExists} "$Preview\caelum-native.install"
    ${AndIf} ${FileExists} "$Preview\uninstall.exe"
      ; Move the startup link before the preview uninstaller can remove it.
      ClearErrors
      ExecWait '"$INSTDIR\caelum.exe" --upgrade-shortcuts "$Preview\caelum.exe"' $0
      ${If} ${Errors}
      ${OrIf} $0 != 0
        MessageBox MB_ICONSTOP "Could not migrate Caelum startup settings. Run setup again." /SD IDOK
        SetErrorLevel 2
        Abort
      ${EndIf}
      ClearErrors
      ExecWait '"$Preview\uninstall.exe" /S _?=$Preview' $0
      ${IfNot} ${Errors}
      ${AndIf} $0 == 0
        ReadRegStr $1 HKCU "${PREVIEW}" "InstallLocation"
        ${If} $1 == ""
          Delete "$Preview\uninstall.exe"
          RMDir "$Preview"
          Goto finish_install
        ${EndIf}
      ${EndIf}
    ${EndIf}
    MessageBox MB_ICONSTOP "Close and uninstall Caelum Native before upgrading Caelum." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  finish_install:
  SetOutPath "$INSTDIR"
  ${If} $Portable == 0
    ${If} ${FileExists} "$INSTDIR\caelum-desktop.exe"
      ClearErrors
      ; Retire the launcher without running the old uninstaller in the shared profile.
      Delete "$INSTDIR\caelum-desktop.exe"
      ${If} ${Errors}
        MessageBox MB_ICONSTOP "Close the older Caelum app and run setup again." /SD IDOK
        SetErrorLevel 2
        Abort
      ${EndIf}
    ${EndIf}
    ; Earlier native packages installed these two notices at the root.
    ${If} ${FileExists} "$INSTDIR\caelum-native.install"
      Delete "$INSTDIR\LICENSE"
      Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
    ${EndIf}
    FileOpen $0 "$INSTDIR\caelum-native.install" w
    FileWrite $0 "${VERSION}$\r$\n"
    FileClose $0
    WriteUninstaller "$INSTDIR\uninstall.exe"
    CreateShortcut "$SMPROGRAMS\Caelum.lnk" "$INSTDIR\caelum.exe"
    ExecWait '"$INSTDIR\caelum.exe" --upgrade-shortcuts'
    WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "Caelum"
    WriteRegStr HKCU "${UNINSTALL}" "MainBinaryName" "caelum.exe"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\caelum.exe"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" "${KIB}"
    WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
    ${If} $Preview == $INSTDIR
      DeleteRegKey HKCU "${PREVIEW}"
    ${EndIf}
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ${If} $SessionLock != ""
    System::Call 'kernel32::CloseHandle(p $SessionLock)'
    Exec '"$INSTDIR\caelum.exe" --restart-after-update'
  ${EndIf}
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  ${IfNot} ${FileExists} "$INSTDIR\caelum-native.install"
    Abort
  ${EndIf}
  ExecWait '"$INSTDIR\caelum.exe" --remove-shortcuts'
  !include "${REMOVAL}"
  Delete "$INSTDIR\caelum-native.install"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"
  ReadRegStr $0 HKCU "${UNINSTALL}" "InstallLocation"
  ${If} $0 == $INSTDIR
    DeleteRegKey HKCU "${UNINSTALL}"
  ${EndIf}
SectionEnd
