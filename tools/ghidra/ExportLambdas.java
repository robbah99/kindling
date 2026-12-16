// For every vtable symbol whose name contains arg1 (e.g. "lambda_"), decompile the
// function pointers it holds (first 6 slots) into file arg0, labelled by vtable name.
//@category AmpliFire

import java.io.PrintWriter;
import java.util.*;

import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileResults;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.listing.Function;
import ghidra.program.model.symbol.Symbol;

public class ExportLambdas extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] a = getScriptArgs();
        DecompInterface di = new DecompInterface();
        di.openProgram(currentProgram);
        Set<Address> done = new HashSet<>();
        try (PrintWriter pw = new PrintWriter(a[0])) {
            for (Symbol s : currentProgram.getSymbolTable().getAllSymbols(true)) {
                String full = s.getName(true);
                if (!full.contains(a[1]) || !s.getName().equals("vftable")) continue;
                for (int i = 0; i < 6; i++) {
                    Address p = toAddr(getInt(s.getAddress().add(4L * i)) & 0xffffffffL);
                    Function f = getFunctionAt(p);
                    if (f == null && currentProgram.getMemory().getBlock(p) != null && currentProgram.getMemory().getBlock(p).isExecute()) {
                        disassemble(p);
                        f = createFunction(p, null);
                    }
                    if (f == null) { pw.printf("%n// ===== %s slot %d -> %s (no function)%n", full, i, p); continue; }
                    if (!done.add(p)) continue;
                    DecompileResults r = di.decompileFunction(f, 60, monitor);
                    pw.printf("%n// ===== %s slot %d -> %s @ %s%n", full, i, f.getName(), p);
                    pw.println(r.decompileCompleted() ? r.getDecompiledFunction().getC() : "// failed");
                }
            }
        }
        di.dispose();
    }
}
