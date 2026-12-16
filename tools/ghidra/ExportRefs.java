// Decompile every function that references a defined string equal to one of args[1..].
// Output file args[0]. Large functions get a long decompiler timeout.
//@category AmpliFire

import java.io.PrintWriter;
import java.util.*;

import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileResults;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.data.StringDataInstance;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.Reference;

public class ExportRefs extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] a = getScriptArgs();
        Set<String> want = new HashSet<>(Arrays.asList(a).subList(1, a.length));
        Map<Function, Set<String>> funcs = new LinkedHashMap<>();
        for (Data d : currentProgram.getListing().getDefinedData(true)) {
            if (!d.hasStringValue()) continue;
            String s = StringDataInstance.getStringDataInstance(d).getStringValue();
            if (s == null || !want.contains(s)) continue;
            for (Reference r : currentProgram.getReferenceManager().getReferencesTo(d.getAddress())) {
                Function f = getFunctionContaining(r.getFromAddress());
                if (f != null) funcs.computeIfAbsent(f, k -> new TreeSet<>()).add(s);
            }
        }
        DecompInterface di = new DecompInterface();
        di.openProgram(currentProgram);
        try (PrintWriter pw = new PrintWriter(a[0])) {
            for (var e : funcs.entrySet()) {
                Function f = e.getKey();
                DecompileResults r = di.decompileFunction(f, 600, monitor);
                pw.printf("%n// ===== %s @ %s size=%d refs=%s%n", f.getName(), f.getEntryPoint(), f.getBody().getNumAddresses(), e.getValue());
                pw.println(r.decompileCompleted() ? r.getDecompiledFunction().getC() : "// failed: " + r.getErrorMessage());
            }
        }
        di.dispose();
        println("functions: " + funcs.size());
    }
}
