// Decompile every function whose entry lies in [arg1, arg2) into file arg0.
//@category AmpliFire

import java.io.PrintWriter;

import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileResults;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.listing.Function;

public class ExportRange extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] a = getScriptArgs();
        Address lo = toAddr(a[1]), hi = toAddr(a[2]);
        DecompInterface di = new DecompInterface();
        di.openProgram(currentProgram);
        int n = 0;
        try (PrintWriter pw = new PrintWriter(a[0])) {
            for (Function f : currentProgram.getFunctionManager().getFunctions(lo, true)) {
                if (f.getEntryPoint().compareTo(hi) >= 0) break;
                if (f.isThunk()) continue;
                DecompileResults r = di.decompileFunction(f, 60, monitor);
                pw.printf("%n// ===== %s @ %s%n", f.getName(), f.getEntryPoint());
                pw.println(r.decompileCompleted() ? r.getDecompiledFunction().getC() : "// failed: " + r.getErrorMessage());
                n++;
            }
        }
        di.dispose();
        println("wrote " + a[0] + " (" + n + " functions)");
    }
}
