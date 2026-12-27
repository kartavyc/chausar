# A busy trader sends a month of about 430 supplier invoices

Scenario `busy-month` (tests/busy-month.yaml), 24 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Vardhman Sanitary Stores: supplier invoices for November 2026 checked

- Story date: 2026-12-16 18:40
- To: nirmala@vardhmansanitary.example
- From: con_desk
- About: si_month Vardhman Sanitary Stores 2026-11
- Purpose: service
- Prepared by: step 19: the workflow close-month ran
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nirmala Shah,
>
> This is November 2026, checked in code from the files you sent: purchase-register-nov.csv, your purchase register (518 lines, 430 invoices), and gstr2b-nov.xlsx, the GSTR-2B (496 lines, 426 invoices), with your payables list bills-payable.csv. Each item names the row of your file it comes from.
>
> What to do first
>
> 1. Invoices your suppliers have not filed. 12 invoices in your register are not in the GSTR-2B, with ₹1,35,251.22 of tax. Ask these suppliers to file them; your CA decides what it means for your credit.
>    - Shree Navkar Pipes (27AAAFA1000A1ZQ), invoice SNP/2015 of 13 November 2026: tax ₹9,354.96, not in the GSTR-2B. Register row 11.
>    - Sagar Ganesh Ceramics (24AAXFC1740R1ZT), invoice SGC/2127 of 20 November 2026: tax ₹3,262.23, not in the GSTR-2B. Register row 57.
>    - Royal Royal Hardware (27AAJFL2998B1Z3), invoice RRH/2237 of 2 November 2026: tax ₹7,638.68, not in the GSTR-2B. Register row 98.
>    - Jai Global Enterprises (24AABFH2739D1ZU), invoice JGE/2348 of 2 November 2026: tax ₹7,916.38, not in the GSTR-2B. Register row 141.
>    - Global Jai Enterprises (06AAMFJ1407L1ZB), invoice GJE/2459 of 18 November 2026: tax ₹20,225.72, not in the GSTR-2B. Register rows 185, 187.
>    - United Krishna Traders (27AAMFJ3109L1Z4), invoice UKT/2571 of 23 November 2026: tax ₹6,034.56, not in the GSTR-2B. Register row 232.
>    - Om Laxmi Industries (24AAAFA2702A1ZL), invoice OLI/2682 of 22 November 2026: tax ₹10,158.49, not in the GSTR-2B. Register rows 277, 278.
>    - Jai Global Sanitaryware (33AATFX3294C1ZV), invoice JGS/2794 of 19 November 2026: tax ₹2,117.61, not in the GSTR-2B. Register row 320.
>    - United Krishna Pipes (07AANFS4444P1ZM), invoice UKP/2904 of 5 November 2026: tax ₹5,590.47, not in the GSTR-2B. Register row 363.
>    - Shree Navkar Pipes (24AARFG3220W1ZQ), invoice SNP/3014 of 15 November 2026: tax ₹16,209.90, not in the GSTR-2B. Register rows 410, 411.
>    - Krishna United Hardware (27AAGFW1222V1ZJ), invoice KUH/3125 of 2 November 2026: tax ₹15,088.32, not in the GSTR-2B. Register row 455.
>    - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/3238 of 18 November 2026: tax ₹31,653.90, not in the GSTR-2B. Register row 503.
>
> 2. Invoices you have not booked. 8 invoices in the GSTR-2B are not in your register, with ₹37,534.32 of tax. Find the bill and book it, or tell your CA if it is not yours.
>    - Sagar Ganesh Faucets (27AAFFN1185S1ZL), invoice XSGF/9100 of 3 November 2026: tax ₹3,600, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 496.
>    - Classic Classic Sanitaryware (27AARFG1518W1ZF), invoice XCCS/9101 of 6 November 2026: tax ₹3,911.94, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 497.
>    - Ganesh Sagar Enterprises (33AAAFA1851A1ZE), invoice XGSE/9102 of 9 November 2026: tax ₹4,223.88, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 498.
>    - Jai Global Ceramics (27AAKFU2184E1Z1), invoice XJGC/9103 of 12 November 2026: tax ₹4,535.82, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 499.
>    - Global Jai Faucets (27AAVFM2517J1ZU), invoice XGJF/9104 of 15 November 2026: tax ₹4,847.76, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 500.
>    - Sagar Ganesh Sanitaryware (06AAEFF2850N1ZA), invoice XSGS/9105 of 18 November 2026: tax ₹5,159.70, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 501.
>    - Classic Classic Enterprises (24AAPFZ3183T1Z1), invoice XCCE/9106 of 21 November 2026: tax ₹5,471.64, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 502.
>    - Mahavir Mahavir Valves (27AAEFF1148N1Z9), invoice XMMV/9107 of 24 November 2026: tax ₹5,783.58, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 503.
>
> 3. Corrections in your books. 38 items:
>    - Shree Navkar Tiles (27AASFP1555Z1ZU), invoice SNT/2024 of 21 November 2026: keyed twice, the same in every figure, so its tax of ₹29,813.49 is counted twice. Register rows 14 and 15.
>    - Krishna United Tiles (07AAFFN2887S1ZC), invoice KUT/2111 of 30 November 2026: keyed twice, the same in every figure, so its tax of ₹3,103.20 is counted twice. Register rows 50 and 51.
>    - Ganesh Sagar Sanitaryware (07AASFP2406Z1Z4), invoice GSS/2200 of 10 November 2026: keyed twice, the same in every figure, so its tax of ₹8,427.51 is counted twice. Register rows 82 and 83.
>    - Global Jai Enterprises (06AAMFJ1407L1ZB), invoice GJE/2287 of 17 November 2026: keyed twice, the same in every figure, so its tax of ₹19,601.68 is counted twice. Register rows 115 and 116.
>    - United Krishna Traders (27AAMFJ3109L1Z4), invoice UKT/2372 of 3 November 2026: keyed twice, the same in every figure, so its tax of ₹16,161.48 is counted twice. Register rows 150 and 151.
>    - Global Jai Enterprises (06AAMFJ1407L1ZB), invoice GJE/2459 of 18 November 2026: keyed twice, the same in every figure, so its tax of ₹12,422.82 is counted twice. Register rows 185 and 186.
>    - Classic Classic Faucets (27AAGFW2073V1Z8), invoice CCF/2547 of 30 November 2026: keyed twice, the same in every figure, so its tax of ₹15,884.28 is counted twice. Register rows 221 and 222.
>    - Navkar Shree Traders (24AALFB2221H1ZX), invoice NST/2634 of 6 November 2026: keyed twice, the same in every figure, so its tax of ₹28,590.31 is counted twice. Register rows 257 and 258.
>    - Jai Global Enterprises (24AABFH2739D1ZU), invoice JGE/2720 of 26 November 2026: keyed twice, the same in every figure, so its tax of ₹12,296.03 is counted twice. Register rows 292 and 293.
>    - Classic Classic Enterprises (24AAPFZ3183T1Z1), invoice CCE/2809 of 25 November 2026: keyed twice, the same in every figure, so its tax of ₹29,726.76 is counted twice. Register rows 325 and 326.
>    - Shree Navkar Traders (27AAZFT2665X1ZI), invoice SNT/2895 of 17 November 2026: keyed twice, the same in every figure, so its tax of ₹1,505.15 is counted twice. Register rows 359 and 360.
>    - Shree Navkar Hardware (27AAHFD2110Y1ZY), invoice SNH/2981 of 24 November 2026: keyed twice, the same in every figure, so its tax of ₹32,267.03 is counted twice. Register rows 396 and 397.
>    - Om Laxmi Industries (24AAAFA2702A1ZL), invoice OLI/3069 of 13 November 2026: keyed twice, the same in every figure, so its tax of ₹11,808.72 is counted twice. Register rows 433 and 434.
>    - Navkar Shree Hardware (27AAVFM1666J1ZM), invoice NSH/3156 of 6 November 2026: keyed twice, the same in every figure, so its tax of ₹3,262.10 is counted twice. Register rows 468 and 469.
>    - Ganesh Sagar Ceramics (24AAJFL1296B1ZK), invoice GSC/3244 of 1 November 2026: keyed twice, the same in every figure, so its tax of ₹19,299.56 is counted twice. Register rows 505 and 506.
>    - Ganesh Sagar Sanitaryware (07AASFP5406Z1Z4), invoice GSS/2089 of 1 November 2026: the GSTIN 07AASFP5406Z1Z4 does not have the form of a GSTIN, or its last character does not follow from the first fourteen, so it may be keyed wrongly. Register row 41.
>    - Global Jai Sanitaryware (27AADFY1962K1ZR), invoice GJS/2124 of 9 November 2026: taxable value ₹1,10,320 and tax ₹13,238.40 make ₹1,23,558.40, but the invoice value is ₹1,23,658.40. Register row 56.
>    - Navkar Shree Tiles (27AADFY1111K1ZA), invoice NST/2190 of 13 November 2026: taxable value ₹1,55,812 and tax ₹28,096.16 make ₹1,83,908.16, but the invoice value is ₹1,83,858.16. Register row 79.
>    - Navkar Shree Tiles (27AADFY1111K1ZA), invoice NST/2190 of 13 November 2026: at 18% on ₹1,55,812 the tax would be ₹28,046.16, and the register has ₹28,096.16. Register row 79.
>    - Jai Global Sanitaryware (27AACFR4074G1ZD), invoice JGS/2454 of 13 November 2026: the GSTIN 27AACFR4074G1ZD does not have the form of a GSTIN, or its last character does not follow from the first fourteen, so it may be keyed wrongly. Register row 183.
>    - Jai Global Sanitaryware (27AACFR1074G1ZD), invoice JGS/2597 of 26 November 2026: taxable value ₹1,15,272.25 and tax ₹5,763.61 make ₹1,21,035.86, but the invoice value is ₹1,21,135.86. Register row 242.
>    - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/2781 of 15 November 2026: taxable value ₹1,06,263 and tax ₹19,177.34 make ₹1,25,440.34, but the invoice value is ₹1,25,390.34. Register row 316.
>    - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/2781 of 15 November 2026: at 18% on ₹1,06,263 the tax would be ₹19,127.34, and the register has ₹19,177.34. Register row 316.
>    - United Krishna Pipes (07AANFS4444P1ZM), invoice UKP/2904 of 5 November 2026: the GSTIN 07AANFS4444P1ZM does not have the form of a GSTIN, or its last character does not follow from the first fourteen, so it may be keyed wrongly. Register row 363.
>    - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/3000 of 2 November 2026: taxable value ₹54,868 and tax ₹9,926.24 make ₹64,794.24, but the invoice value is ₹64,744.24. Register row 405.
>    - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/3000 of 2 November 2026: at 18% on ₹54,868 the tax would be ₹9,876.24, and the register has ₹9,926.24. Register row 405.
>    - United Krishna Tiles (27AAEFF1999N1ZQ), invoice UKT/3067 of 3 November 2026: taxable value ₹1,11,555 and tax ₹31,235.40 make ₹1,42,790.40, but the invoice value is ₹1,42,890.40. Register row 432.
>    - Laxmi Om Fittings (06AARFG2369W1Z8), invoice LOF/3204 of 3 November 2026: taxable value ₹1,33,046 and tax ₹34,599.98 make ₹1,67,645.98, but the invoice value is ₹1,67,745.98. Register rows 489, 490.
>    - Laxmi Om Polymers (24AAHFD1259Y1ZO), invoice LOP/2041 of 13 November 2026: already in your register for October 2026, and booked again this month. Register row 21.
>    - Ganesh Sagar Faucets (27AAHFD2961Y1ZF), invoice GSF/2341 of 13 November 2026: already in your register for October 2026, and booked again this month. Register row 137.
>    - Om Laxmi Industries (24AAAFA2702A1ZL), invoice OLI/2360 of 23 November 2026: already in your register for October 2026, and booked again this month. Register row 145.
>    - Krishna United Pipes (33AAPFZ2332T1ZD), invoice KUP/2640 of 22 November 2026: already in your register for October 2026, and booked again this month. Register row 260.
>    - United Krishna Hardware (27AAWFV2554M1Z9), invoice UKH/2941 of 8 November 2026: already in your register for October 2026, and booked again this month. Register row 377.
>    - Prime Modern Polymers (27AAKFU3035E1Z9), invoice PMP/3240 of 24 November 2026: already in your register for October 2026, and booked again this month. Register row 504.
>    - Ganesh Sagar Sanitaryware (07AASFP5406Z1Z4), invoice GSS/2089 of 1 November 2026: your register has GSTIN 07AASFP5406Z1Z4 and the GSTR-2B has 07AASFP2406Z1Z4 (Ganesh Sagar Sanitaryware) for the same invoice number and taxable value. Register row 41, GSTR-2B row 41.
>    - Laxmi Om Valves (27AAHFD2961Y1ZF), invoice LOV/2231 of 11 November 2026: your register has GSTIN 27AAHFD2961Y1ZF and the GSTR-2B has 27AAGFW2924V1Z8 (Laxmi Om Valves) for the same invoice number and taxable value. Register row 96, GSTR-2B row 93.
>    - Jai Global Sanitaryware (27AACFR4074G1ZD), invoice JGS/2454 of 13 November 2026: your register has GSTIN 27AACFR4074G1ZD and the GSTR-2B has 27AACFR1074G1ZD (Jai Global Sanitaryware) for the same invoice number and taxable value. Register row 183, GSTR-2B row 176.
>    - Global Jai Enterprises (07AANFS1444P1ZM), invoice GJE/2700 of 30 November 2026: your register has GSTIN 07AANFS1444P1ZM and the GSTR-2B has 06AAMFJ1407L1ZB (Global Jai Enterprises) for the same invoice number and taxable value. Register row 284, GSTR-2B row 269.
>
> 4. Supplier bills unpaid for a long time. 58 bills, with ₹14,50,270 pending, are past the 180 days from their date that your CA gave us, or 30 days or less from reaching it:
>    - Sagar Ganesh Faucets, bill SGF/B701 of 8 April 2026: ₹2,389 pending; it passed 180 days on 5 October 2026. Payables row 7.
>    - Prime Modern Industries, bill PMI/B702 of 15 May 2026: ₹2,778 pending; it passed 180 days on 11 November 2026. Payables row 8.
>    - Shree Navkar Tiles, bill SNT/B703 of 22 June 2026: ₹3,167 pending; it reaches 180 days on 19 December 2026. Payables row 9.
>    - Sagar Ganesh Ceramics, bill SGC/B704 of 1 July 2026: ₹3,556 pending; it reaches 180 days on 28 December 2026. Payables row 10.
>    - Shree Navkar Traders, bill SNT/B709 of 8 March 2026: ₹5,501 pending; it passed 180 days on 4 September 2026. Payables row 15.
>    - Sagar Ganesh Sanitaryware, bill SGS/B710 of 15 April 2026: ₹5,890 pending; it passed 180 days on 12 October 2026. Payables row 16.
>    - Shree Navkar Pipes, bill SNP/B712 of 1 June 2026: ₹6,668 pending; it passed 180 days on 28 November 2026. Payables row 18.
>    - Om Laxmi Fittings, bill OLF/B713 of 8 July 2026: ₹7,057 pending; it reaches 180 days on 4 January 2027. Payables row 19.
>    - Global Jai Sanitaryware, bill GJS/B718 of 15 March 2026: ₹9,002 pending; it passed 180 days on 11 September 2026. Payables row 24.
>    - Om Laxmi Polymers, bill OLP/B719 of 22 April 2026: ₹9,391 pending; it passed 180 days on 19 October 2026. Payables row 25.
>    - Krishna United Pipes, bill KUP/B720 of 1 May 2026: ₹9,780 pending; it passed 180 days on 28 October 2026. Payables row 26.
>    - Global Jai Faucets, bill GJF/B721 of 8 June 2026: ₹10,169 pending; it passed 180 days on 5 December 2026. Payables row 27.
>    - Laxmi Om Polymers, bill LOP/B727 of 22 March 2026: ₹12,503 pending; it passed 180 days on 18 September 2026. Payables row 33.
>    - United Krishna Pipes, bill UKP/B728 of 1 April 2026: ₹12,892 pending; it passed 180 days on 28 September 2026. Payables row 34.
>    - Jai Global Faucets, bill JGF/B729 of 8 May 2026: ₹13,281 pending; it passed 180 days on 4 November 2026. Payables row 35.
>    - Laxmi Om Industries, bill LOI/B730 of 15 June 2026: ₹13,670 pending; it passed 180 days on 12 December 2026. Payables row 36.
>    - Laxmi Om Valves, bill LOV/B736 of 1 March 2026: ₹16,004 pending; it passed 180 days on 28 August 2026. Payables row 42.
>    - United Krishna Traders, bill UKT/B737 of 8 April 2026: ₹16,393 pending; it passed 180 days on 5 October 2026. Payables row 43.
>    - Jai Global Sanitaryware, bill JGS/B738 of 15 May 2026: ₹16,782 pending; it passed 180 days on 11 November 2026. Payables row 44.
>    - Navkar Shree Tiles, bill NST/B739 of 22 June 2026: ₹17,171 pending; it reaches 180 days on 19 December 2026. Payables row 45.
>    - Ganesh Sagar Ceramics, bill GSC/B740 of 1 July 2026: ₹17,560 pending; it reaches 180 days on 28 December 2026. Payables row 46.
>    - Navkar Shree Traders, bill NST/B745 of 8 March 2026: ₹19,505 pending; it passed 180 days on 4 September 2026. Payables row 51.
>    - Ganesh Sagar Sanitaryware, bill GSS/B746 of 15 April 2026: ₹19,894 pending; it passed 180 days on 12 October 2026. Payables row 52.
>    - Modern Prime Polymers, bill MPP/B747 of 22 May 2026: ₹20,283 pending; it passed 180 days on 18 November 2026. Payables row 53.
>    - Navkar Shree Pipes, bill NSP/B748 of 1 June 2026: ₹20,672 pending; it passed 180 days on 28 November 2026. Payables row 54.
>    - Ganesh Sagar Faucets, bill GSF/B749 of 8 July 2026: ₹21,061 pending; it reaches 180 days on 4 January 2027. Payables row 55.
>    - Classic Classic Sanitaryware, bill CCS/B754 of 15 March 2026: ₹23,006 pending; it passed 180 days on 11 September 2026. Payables row 60.
>    - Royal Royal Pipes, bill RRP/B756 of 1 May 2026: ₹23,784 pending; it passed 180 days on 28 October 2026. Payables row 62.
>    - Classic Classic Faucets, bill CCF/B757 of 8 June 2026: ₹24,173 pending; it passed 180 days on 5 December 2026. Payables row 63.
>    - Mahavir Mahavir Industries, bill MMI/B758 of 15 July 2026: ₹24,562 pending; it reaches 180 days on 11 January 2027. Payables row 64.
>    - Classic Classic Enterprises, bill CCE/B763 of 22 March 2026: ₹26,507 pending; it passed 180 days on 18 September 2026. Payables row 69.
>    - Shree Navkar Pipes, bill SNP/B764 of 1 April 2026: ₹26,896 pending; it passed 180 days on 28 September 2026. Payables row 70.
>    - Sagar Ganesh Faucets, bill SGF/B765 of 8 May 2026: ₹27,285 pending; it passed 180 days on 4 November 2026. Payables row 71.
>    - Prime Modern Valves, bill PMV/B772 of 1 March 2026: ₹30,008 pending; it passed 180 days on 28 August 2026. Payables row 78.
>    - Shree Navkar Traders, bill SNT/B773 of 8 April 2026: ₹30,397 pending; it passed 180 days on 5 October 2026. Payables row 79.
>    - Sagar Ganesh Sanitaryware, bill SGS/B774 of 15 May 2026: ₹30,786 pending; it passed 180 days on 11 November 2026. Payables row 80.
>    - Prime Modern Polymers, bill PMP/B775 of 22 June 2026: ₹31,175 pending; it reaches 180 days on 19 December 2026. Payables row 81.
>    - Shree Navkar Pipes, bill SNP/B776 of 1 July 2026: ₹31,564 pending; it reaches 180 days on 28 December 2026. Payables row 82.
>    - Krishna United Traders, bill KUT/B781 of 8 March 2026: ₹33,509 pending; it passed 180 days on 4 September 2026. Payables row 87.
>    - Global Jai Sanitaryware, bill GJS/B782 of 15 April 2026: ₹33,898 pending; it passed 180 days on 12 October 2026. Payables row 88.
>    - Om Laxmi Polymers, bill OLP/B783 of 22 May 2026: ₹34,287 pending; it passed 180 days on 18 November 2026. Payables row 89.
>    - Krishna United Pipes, bill KUP/B784 of 1 June 2026: ₹34,676 pending; it passed 180 days on 28 November 2026. Payables row 90.
>    - Global Jai Faucets, bill GJF/B785 of 8 July 2026: ₹35,065 pending; it reaches 180 days on 4 January 2027. Payables row 91.
>    - Jai Global Sanitaryware, bill JGS/B790 of 15 March 2026: ₹37,010 pending; it passed 180 days on 11 September 2026. Payables row 96.
>    - Laxmi Om Polymers, bill LOP/B791 of 22 April 2026: ₹37,399 pending; it passed 180 days on 19 October 2026. Payables row 97.
>    - United Krishna Pipes, bill UKP/B792 of 1 May 2026: ₹37,788 pending; it passed 180 days on 28 October 2026. Payables row 98.
>    - Jai Global Faucets, bill JGF/B793 of 8 June 2026: ₹38,177 pending; it passed 180 days on 5 December 2026. Payables row 99.
>    - Laxmi Om Industries, bill LOI/B794 of 15 July 2026: ₹38,566 pending; it reaches 180 days on 11 January 2027. Payables row 100.
>    - Laxmi Om Valves, bill LOV/B800 of 1 April 2026: ₹40,900 pending; it passed 180 days on 28 September 2026. Payables row 106.
>    - United Krishna Traders, bill UKT/B801 of 8 May 2026: ₹41,289 pending; it passed 180 days on 4 November 2026. Payables row 107.
>    - Jai Global Sanitaryware, bill JGS/B802 of 15 June 2026: ₹41,678 pending; it passed 180 days on 12 December 2026. Payables row 108.
>    - Modern Prime Valves, bill MPV/B808 of 1 March 2026: ₹44,012 pending; it passed 180 days on 28 August 2026. Payables row 114.
>    - Navkar Shree Traders, bill NST/B809 of 8 April 2026: ₹44,401 pending; it passed 180 days on 5 October 2026. Payables row 115.
>    - Modern Prime Polymers, bill MPP/B811 of 22 June 2026: ₹45,179 pending; it reaches 180 days on 19 December 2026. Payables row 117.
>    - Navkar Shree Pipes, bill NSP/B812 of 1 July 2026: ₹45,568 pending; it reaches 180 days on 28 December 2026. Payables row 118.
>    - Royal Royal Traders, bill RRT/B817 of 8 March 2026: ₹47,513 pending; it passed 180 days on 4 September 2026. Payables row 123.
>    - Classic Classic Sanitaryware, bill CCS/B818 of 15 April 2026: ₹47,902 pending; it passed 180 days on 12 October 2026. Payables row 124.
>    - Mahavir Mahavir Polymers, bill MMP/B819 of 22 May 2026: ₹48,291 pending; it passed 180 days on 18 November 2026. Payables row 125.
>
> How the tax in your register and in the GSTR-2B differ
>
> - Your register has ₹73,99,406.10 of tax.
> - The GSTR-2B has ₹70,54,369.27 of tax.
> - Your register has ₹3,45,036.83 more tax than the GSTR-2B. It is made up of:
>   - Invoices not in the GSTR-2B: ₹1,35,251.22 more in your register
>   - Lines keyed twice: ₹2,44,170.12 more in your register
>   - Invoices booked in an earlier month and not in this GSTR-2B: ₹0
>   - Invoices in both whose tax differs, listed below: ₹3,150 more in your register
>   - Differences within ₹1 on an invoice, treated as rounding: ₹0.19 more in the GSTR-2B
>   - GSTR-2B invoices not in your register: ₹37,534.32 more in the GSTR-2B
>   - Not explained by any item: ₹0
>
> Invoices in both whose figures differ
>
> Ask the supplier which figure is right, or correct your books.
> - Jai Global Sanitaryware (33AATFX3294C1ZV), invoice JGS/2033 of 2 November 2026: tax ₹26,438.60 in your register and ₹26,138.60 in the GSTR-2B, ₹300 more in your register. Register rows 18, 19, GSTR-2B rows 18, 19.
> - Modern Prime Valves (27AAFFN2036S1ZT), invoice MPV/2163 of 19 November 2026: tax ₹12,781.62 in your register and ₹12,481.62 in the GSTR-2B, ₹300 more in your register. Register row 69, GSTR-2B row 67.
> - Navkar Shree Tiles (27AADFY1111K1ZA), invoice NST/2190 of 13 November 2026: tax ₹28,096.16 in your register and ₹28,046.16 in the GSTR-2B, ₹50 more in your register. Register row 79, GSTR-2B row 77.
> - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/2291 of 21 November 2026: tax ₹25,576.25 in your register and ₹25,276.25 in the GSTR-2B, ₹300 more in your register. Register row 119, GSTR-2B row 114.
> - Om Laxmi Fittings (29AASFP3257Z1ZN), invoice OLF/2421 of 2 November 2026: tax ₹7,835.26 in your register and ₹7,535.26 in the GSTR-2B, ₹300 more in your register. Register row 171, GSTR-2B row 164.
> - Sagar Ganesh Enterprises (29AANFS2295P1Z5), invoice SGE/2549 of 12 November 2026: tax ₹7,209.87 in your register and ₹6,909.87 in the GSTR-2B, ₹300 more in your register. Register rows 223, 224, GSTR-2B rows 212, 213.
> - Om Laxmi Valves (27AATFX1592C1ZR), invoice OLV/2679 of 27 November 2026: tax ₹31,716.18 in your register and ₹31,416.18 in the GSTR-2B, ₹300 more in your register. Register row 276, GSTR-2B row 263.
> - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/2781 of 15 November 2026: tax ₹19,177.34 in your register and ₹19,127.34 in the GSTR-2B, ₹50 more in your register. Register row 316, GSTR-2B row 300.
> - Classic Classic Enterprises (24AAPFZ3183T1Z1), invoice CCE/2809 of 25 November 2026: tax ₹33,076.74 in your register and ₹32,776.74 in the GSTR-2B, ₹300 more in your register. Register rows 325, 327, GSTR-2B rows 308, 309.
> - Ganesh Sagar Ceramics (24AAJFL1296B1ZK), invoice GSC/2936 of 27 November 2026: tax ₹7,151.58 in your register and ₹6,851.58 in the GSTR-2B, ₹300 more in your register. Register row 376, GSTR-2B row 356.
> - Royal Royal Traders (29AAKFU1333E1Z8), invoice RRT/3000 of 2 November 2026: tax ₹9,926.24 in your register and ₹9,876.24 in the GSTR-2B, ₹50 more in your register. Register row 405, GSTR-2B row 384.
> - United Krishna Tiles (27AAEFF1999N1ZQ), invoice UKT/3067 of 3 November 2026: tax ₹31,235.40 in your register and ₹30,935.40 in the GSTR-2B, ₹300 more in your register. Register row 432, GSTR-2B row 409.
> - Modern Prime Valves (27AAFFN2036S1ZT), invoice MPV/3196 of 18 November 2026: tax ₹28,374.84 in your register and ₹28,074.84 in the GSTR-2B, ₹300 more in your register. Register row 485, GSTR-2B row 459.
>
> Matched although the invoice number is written differently
>
> - Ganesh Sagar Ceramics (24AAJFL1296B1ZK): GSC/2052 in your register and GSC-2052 in the GSTR-2B, register rows 26, 27, GSTR-2B rows 26, 27.
> - Ganesh Sagar Enterprises (33AAAFA1851A1ZE): GSE/2266 in your register and GSE-2266 in the GSTR-2B, register row 108, GSTR-2B row 104.
> - Navkar Shree Tiles (27AADFY1111K1ZA): NST/2478 in your register and NST-2478 in the GSTR-2B, register row 195, GSTR-2B row 185.
> - Krishna United Pipes (33AAPFZ2332T1ZD): KUP/2690 in your register and KUP-2690 in the GSTR-2B, register row 281, GSTR-2B row 266.
> - Krishna United Tiles (07AAFFN2887S1ZC): KUT/3116 in your register and KUT-3116 in the GSTR-2B, register row 452, GSTR-2B row 428.
>
> For your CA to look at
>
> This is what the files say, not advice. Your CA decides what each one means.
> - Modern Prime Industries (27AANFS3146P1ZH), invoice MPI/2270 of 10 November 2026: the supplier is in your state and the invoice carries IGST of ₹24,813.90. Register row 110.
> - Navkar Shree Traders (24AALFB2221H1ZX), invoice NST/2302 of 20 October 2026: dated outside November 2026 and booked in this month’s register. Register row 122.
> - Sagar Ganesh Faucets (27AAFFN1185S1ZL), invoice SGF/2632 of 20 October 2026: dated outside November 2026 and booked in this month’s register. Register row 256.
> - Ganesh Sagar Ceramics (24AAJFL1296B1ZK), invoice GSC/2810 of 3 November 2026: the supplier is in another state and the invoice carries CGST and SGST of ₹7,129.20. Register row 328.
> - Royal Royal Pipes (06AABFH1888D1ZK), invoice RRP/2930 of 20 October 2026: dated outside November 2026 and booked in this month’s register. Register row 374.
> - Shree Navkar Pipes (27AAAFA1000A1ZQ), invoice SNP/3142 of 22 November 2026: the supplier is in your state and the invoice carries IGST of ₹1,253.70. Register row 461.
> - Royal Royal Pipes (06AABFH1888D1ZK), invoice RRP/3171 of 20 October 2026: dated outside November 2026 and booked in this month’s register. Register rows 474, 475.
> - Laxmi Om Valves (27AAGFW2924V1Z8), invoice LOV/3231 of 20 October 2026: dated outside November 2026 and booked in this month’s register. Register rows 500, 501.
> - Jai Global Enterprises (24AABFH2739D1ZU), invoice JGE/3261 of 15 November 2026: the supplier is in another state and the invoice carries CGST and SGST of ₹26,788.14. Register row 513.
> - Ganesh Sagar Enterprises (33AAAFA1851A1ZE), invoice XGSE/9102 of 9 November 2026: the GSTR-2B marks this invoice as reverse charge. GSTR-2B row 498.
> - Sagar Ganesh Sanitaryware (06AAEFF2850N1ZA), invoice XSGS/9105 of 18 November 2026: the GSTR-2B marks credit on this invoice as not available. GSTR-2B row 501.
>
> What we could not check
>
> - Credit notes, debit notes and the other sheets of the GSTR-2B are not read in this version, and pictures or PDFs of single bills are never read.
>
> If an item has an explanation, such as an invoice booked under another number, reply and tell us and we will note it. We do not file returns or give tax advice; every item here is information from your files.
>
> Regards,
> Hetal Desai
> Khata Check Services
