Option Explicit

' The native Rust release and WScript launch without a terminal window.
Dim shell, files, root, executable, command, argument, logFile, result
Dim buildRequested, firstArgument, index, powershell, buildCommand
Set shell = CreateObject("WScript.Shell")
Set files = CreateObject("Scripting.FileSystemObject")
root = files.GetParentFolderName(WScript.ScriptFullName)
shell.CurrentDirectory = root
buildRequested = False
firstArgument = 0
If WScript.Arguments.Count > 0 Then
    If WScript.Arguments(0) = "--build-native" Then
        buildRequested = True
        firstArgument = 1
    End If
End If

If buildRequested Then
    logFile = files.BuildPath(shell.ExpandEnvironmentStrings("%TEMP%"), "Photo-viewer-Rust-build.log")
    powershell = files.BuildPath(shell.ExpandEnvironmentStrings("%SystemRoot%"), "System32\WindowsPowerShell\v1.0\powershell.exe")
    buildCommand = QuoteArgument(powershell) & " -NoProfile -ExecutionPolicy Bypass -File " & _
        QuoteArgument(files.BuildPath(root, "scripts\build-rust.ps1"))
    command = QuoteArgument(shell.ExpandEnvironmentStrings("%COMSPEC%")) & " /d /s /c " & _
        Chr(34) & buildCommand & _
        " > " & QuoteArgument(logFile) & " 2>&1" & Chr(34)
    result = shell.Run(command, 0, True)
    If result <> 0 Then
        MsgBox "Photo viewer could not finish its Rust build." & vbCrLf & _
            "The offline build needs an installed Rust toolchain and cached dependencies." & _
            vbCrLf & "Build details: " & logFile, vbExclamation, "Photo viewer"
        WScript.Quit 1
    End If
End If

executable = files.BuildPath(root, "dist\Photo viewer\Photo viewer.exe")
If Not files.FileExists(executable) Then
    executable = files.BuildPath(root, "dist\Photo viewer Rust\Photo viewer.exe")
End If
If Not files.FileExists(executable) Then
    executable = files.BuildPath(root, "build\rust\release\photo-viewer.exe")
End If
If Not files.FileExists(executable) Then
    MsgBox "The Rust Photo viewer has not been built yet." & vbCrLf & vbCrLf & _
        "Build it with:" & vbCrLf & _
        "powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-rust.ps1" & _
        vbCrLf & vbCrLf & "Or extract the complete Photo-viewer-Windows.zip portable release.", _
        vbInformation, "Photo viewer"
    WScript.Quit 1
End If

command = QuoteArgument(executable)
For index = firstArgument To WScript.Arguments.Count - 1
    command = command & " " & QuoteArgument(CStr(WScript.Arguments(index)))
Next
' The executable is a GUI application: show its normal window directly.
shell.Run command, 1, False

Function QuoteArgument(value)
    ' Follow Windows argv quoting, including paths ending in a backslash.
    Dim output, slashes, index, character
    output = Chr(34)
    slashes = 0
    For index = 1 To Len(value)
        character = Mid(value, index, 1)
        If character = "\" Then
            slashes = slashes + 1
        Else
            If character = Chr(34) Then
                output = output & String(slashes * 2 + 1, "\") & Chr(34)
            Else
                output = output & String(slashes, "\") & character
            End If
            slashes = 0
        End If
    Next
    QuoteArgument = output & String(slashes * 2, "\") & Chr(34)
End Function
