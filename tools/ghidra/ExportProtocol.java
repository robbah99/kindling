// Decompile the functions that matter for the USB protocol and parameter map.
// Seeds: functions that reference interesting strings or call HID/file I/O imports.
// Also pulls in their direct callees and callers. Output: one C file (script arg 0).
//@category AmpliFire

import java.io.PrintWriter;
import java.util.*;
import java.util.regex.Pattern;

import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileResults;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.data.StringDataInstance;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;

public class ExportProtocol extends GhidraScript {
    static final Pattern STRINGS = Pattern.compile(
        "AmplifireEditorService|USBDevice|HIDDevice|hid_|Device ready|bootloader|Unrecognized entry|"
        + "Data Segment|CRC =|File Type|Threshold|Global Threshold|PowerAmp|Interval 1|Cabinet");
    static final Pattern IMPORTS = Pattern.compile("HidD_.*|WriteFile|ReadFile|DeviceIoControl|SetupDi.*");

    @Override
    public void run() throws Exception {
        String out = getScriptArgs().length > 0 ? getScriptArgs()[0] : "/tmp/amplifire-decomp.c";
        Listing listing = currentProgram.getListing();
        FunctionManager fm = currentProgram.getFunctionManager();
        ReferenceManager rm = currentProgram.getReferenceManager();
        Set<Function> seeds = new LinkedHashSet<>();
        Map<Function, Set<String>> why = new HashMap<>();

        for (Data d : listing.getDefinedData(true)) {
            if (!d.hasStringValue()) continue;
            String s = StringDataInstance.getStringDataInstance(d).getStringValue();
            if (s == null || !STRINGS.matcher(s).find()) continue;
            for (Reference r : rm.getReferencesTo(d.getAddress())) {
                Function f = fm.getFunctionContaining(r.getFromAddress());
                if (f != null) { seeds.add(f); why.computeIfAbsent(f, k -> new TreeSet<>()).add("str: " + s); }
            }
        }
        for (Symbol sym : currentProgram.getSymbolTable().getExternalSymbols()) {
            if (!IMPORTS.matcher(sym.getName()).matches()) continue;
            for (Reference r : sym.getReferences()) {
                Function f = fm.getFunctionContaining(r.getFromAddress());
                if (f == null) continue;
                // Imports are called through thunks; follow callers of the thunk too.
                if (f.isThunk()) {
                    for (Function c : f.getCallingFunctions(monitor)) { seeds.add(c); why.computeIfAbsent(c, k -> new TreeSet<>()).add("imp: " + sym.getName()); }
                } else { seeds.add(f); why.computeIfAbsent(f, k -> new TreeSet<>()).add("imp: " + sym.getName()); }
            }
        }

        Set<Function> all = new LinkedHashSet<>(seeds);
        for (Function f : seeds) {
            all.addAll(f.getCalledFunctions(monitor));
            all.addAll(f.getCallingFunctions(monitor));
        }
        all.removeIf(f -> f.isThunk() || f.isExternal() || f.getBody().getNumAddresses() > 20000);

        DecompInterface di = new DecompInterface();
        di.openProgram(currentProgram);
        try (PrintWriter pw = new PrintWriter(out)) {
            pw.printf("// %d seed functions, %d total%n", seeds.size(), all.size());
            for (Function f : all) {
                if (monitor.isCancelled()) break;
                DecompileResults res = di.decompileFunction(f, 60, monitor);
                pw.printf("%n// ===== %s @ %s%s%n", f.getName(), f.getEntryPoint(),
                    seeds.contains(f) ? " SEED " + why.getOrDefault(f, Set.of()) : "");
                pw.println(res.decompileCompleted() ? res.getDecompiledFunction().getC() : "// decompile failed: " + res.getErrorMessage());
            }
        }
        di.dispose();
        println("wrote " + out + " (" + all.size() + " functions)");
    }
}
