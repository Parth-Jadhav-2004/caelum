Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\CaelumNative"
Name "Caelum Native"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Caelum Native"
InstallDirRegKey HKCU "${UNINSTALL}" "InstallLocation"
Icon "..\..\src-tauri\icons\icon.ico"
UninstallIcon "..\..\src-tauri\icons\icon.ico"
ShowInstDetails show
ShowUninstDetails show
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Caelum Native"
VIAddVersionKey "FileDescription" "Caelum Native setup"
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
  ${EndIf}
FunctionEnd

Section "Caelum" Main
  ; File /r would silently replace unrelated DLLs in a nonempty folder.
  ; Only a registered install may reuse its own marked directory.
  ReadRegStr $2 HKCU "${UNINSTALL}" "InstallLocation"
  ${If} $Portable == 0
  ${AndIf} $2 == $INSTDIR
  ${AndIf} ${FileExists} "$INSTDIR\caelum-native.install"
    Goto directory_ok
  ${EndIf}
  FindFirst $0 $1 "$INSTDIR\*"
  ${DoWhile} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
      FindClose $0
      MessageBox MB_ICONSTOP "Choose an empty directory or your existing Caelum Native installation." /SD IDOK
      SetErrorLevel 2
      Abort
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0
  directory_ok:
  SetOutPath "$INSTDIR"
  File /r "${STAGE}\*"
  ${If} $Portable == 0
    FileOpen $0 "$INSTDIR\caelum-native.install" w
    FileWrite $0 "${VERSION}$\r$\n"
    FileClose $0
    WriteUninstaller "$INSTDIR\uninstall.exe"
    CreateShortcut "$SMPROGRAMS\Caelum Native.lnk" "$INSTDIR\caelum.exe"
    ExecWait '"$INSTDIR\caelum.exe" --upgrade-shortcuts'
    WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "Caelum Native"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\caelum.exe"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" "${KIB}"
    WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ${EndIf}
SectionEnd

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
