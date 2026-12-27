# Supplier invoice check and exception list

A desk that checks a small business's supplier invoices each month. The client sends their purchase register, the GSTR-2B and, if they want it, their payables list, as they download them. Code reads each file with a layout the owner confirmed once, checks every invoice against the GSTR-2B, its own figures and the GSTIN rules, explains the whole difference in tax in lines that add up, lists unpaid bills nearing the days the client's CA gave, and prepares one report in which every item names its row. The owner approves every message and every invoice.

It does not type in bills from photos or PDFs, file returns, decide on credit or give tax advice. Read `business.yaml` for what to check before relying on it, above all the columns of the real GSTR-2B download.
