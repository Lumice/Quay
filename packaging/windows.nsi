Unicode true
!include "x64.nsh"
Name "Quay"
OutFile "../out/Quay-Setup-x64.exe"
Icon "../icons/icon.ico"
InstallDir "$LOCALAPPDATA\Programs\Quay"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Quay" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Quay"
Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK "Quay requires 64-bit Windows."
    Abort
  ${EndIf}
FunctionEnd
Section
  SetOutPath "$INSTDIR"
  File /oname=Quay.exe "${WINBUILD}/workbench.exe"
  File "${WINBUILD}/WebView2Loader.dll"
  File /oname=LICENSE.txt "../LICENSE"
  File "update.pub"
  File "../out/NOTICE.txt"
  File /oname=Inter-LICENSE.txt "../node_modules/@fontsource-variable/inter/LICENSE"
  File /oname=Lucide-LICENSE.txt "../node_modules/@lucide/svelte/LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Quay.lnk" "$INSTDIR\Quay.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Quay"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Quay.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd
Section "Uninstall"
  Delete "$SMPROGRAMS\Quay.lnk"
  Delete "$INSTDIR\.quay-update\setup.exe"
  RMDir "$INSTDIR\.quay-update"
  Delete "$INSTDIR\Quay.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\update.pub"
  Delete "$INSTDIR\NOTICE.txt"
  Delete "$INSTDIR\Inter-LICENSE.txt"
  Delete "$INSTDIR\Lucide-LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
