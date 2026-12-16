# Coming from a legacy report?

Import the source file once: rpt-studio lowers it into the neutral project IR
and lists every decision it made in the **Losses** view. Import is **coverage or
error** — a construct either becomes real report content, or the import reports a
structured diagnostic. Nothing is silently replaced by a placeholder.

- [Import Crystal](command:rpt-studio.importCrystal) `.rpt`
- [Import SSRS](command:rpt-studio.importRdl) `.rdl`
- [Import JasperReports](command:rpt-studio.importJrxml) `.jrxml`
- [Import BIRT](command:rpt-studio.importBirt) `.rptdesign`
- [Import FastReport](command:rpt-studio.importFrx) `.frx`
- [Import Stimulsoft](command:rpt-studio.importMrt) `.mrt`
- [Import DevExpress](command:rpt-studio.importRepx) `.repx`

After the import opens, check **Losses** for what needs a decision and open
`import-report.json` beside the report for the full ledger. The four external
boundaries (`hostData`, `fontLicense`, `foreignRuntime`, `nativeLibrary`) stay
out of scope by design; the Losses view says which one applies.

Next: [New reportset](command:rpt-studio.newReportset) starts a blank page, or
[Open Designer](command:rpt-studio.openDesigner) opens the imported report.
