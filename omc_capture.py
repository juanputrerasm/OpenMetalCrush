"""LLDB commands for the local macOS OMC development launcher."""
from pathlib import Path
import shutil
import tempfile
import lldb


def save(kind):
    process = lldb.debugger.GetSelectedTarget().GetProcess()
    base = Path.home() / 'Library/Application Support/OpenMetalCrush/cores'
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(prefix=f'{kind}-{process.GetProcessID()}-', dir=base))
    exe = Path(process.GetTarget().GetExecutable().fullpath)
    shutil.copy2(exe, folder / exe.name)
    result = lldb.SBCommandReturnObject()
    command = f'process save-core -s modified-memory "{folder}/memory.core"'
    lldb.debugger.GetCommandInterpreter().HandleCommand(command, result)
    if result.Succeeded():
        print(f'OMC {kind} core saved in {folder}', flush=True)
    else:
        print(f'OMC core capture failed: {result.GetError()}', flush=True)
