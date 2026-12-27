# A month of 640 orders is matched and reported whole

Scenario `a-month-of-640-orders` (tests/a-month-of-640-orders.yaml), 10 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Meera Tea Traders: Amazon, October 2026, settlement and margins

- Story date: 2026-12-16 15:40
- To: meera@meeratea.example
- From: con_desk
- About: ss_month 2026-10
- Purpose: service
- Prepared by: step 2: the workflow close-month ran
- Released by: step 3: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> This is your Amazon month of October 2026, worked out in code from the files you sent. Every figure comes from the rows named beside it. The three things to act on come first, the detail after.
>
> Three things first
>
> 1. Money you have not received. 10 shipped orders have no payment at all, though the waiting time has passed: ₹3,218.89 by your fee card.
> 2. What to raise with Amazon. Against your fee card, the payments are ₹5,129.89 short in all, ₹23 of it tax collected at source for your CA to look at, the rest in these items:
>    - Not paid: 405-2135: ₹449.30
>    - Not paid: 405-2327: ₹449.30
>    - Not paid: 405-2519: ₹449.30
>    - Not paid: 405-2007: ₹334.66
>    - Not paid: 405-2199: ₹334.66
>    - Not paid: 405-2391: ₹334.66
>    - Not paid: 405-2583: ₹334.66
>    - Not paid: 405-2071: ₹177.45
>    - Not paid: 405-2263: ₹177.45
>    - Not paid: 405-2455: ₹177.45
>    - Fee above your fee card: 405-2003: ₹23.60
>    - Fee above your fee card: 405-2011: ₹23.60
>    - Fee above your fee card: 405-2019: ₹23.60
>    - Fee above your fee card: 405-2027: ₹23.60
>    - Fee above your fee card: 405-2035: ₹23.60
>    - Fee above your fee card: 405-2043: ₹23.60
>    - Fee above your fee card: 405-2051: ₹23.60
>    - Fee above your fee card: 405-2059: ₹23.60
>    - Fee above your fee card: 405-2067: ₹23.60
>    - Fee above your fee card: 405-2075: ₹23.60
>    - Fee above your fee card: 405-2083: ₹23.60
>    - Fee above your fee card: 405-2091: ₹23.60
>    - Fee above your fee card: 405-2099: ₹23.60
>    - Fee above your fee card: 405-2107: ₹23.60
>    - Fee above your fee card: 405-2115: ₹23.60
>    - Fee above your fee card: 405-2123: ₹23.60
>    - Fee above your fee card: 405-2131: ₹23.60
>    - Fee above your fee card: 405-2139: ₹23.60
>    - Fee above your fee card: 405-2147: ₹23.60
>    - Fee above your fee card: 405-2155: ₹23.60
>    - Fee above your fee card: 405-2163: ₹23.60
>    - Fee above your fee card: 405-2171: ₹23.60
>    - Fee above your fee card: 405-2179: ₹23.60
>    - Fee above your fee card: 405-2187: ₹23.60
>    - Fee above your fee card: 405-2195: ₹23.60
>    - Fee above your fee card: 405-2203: ₹23.60
>    - Fee above your fee card: 405-2211: ₹23.60
>    - Fee above your fee card: 405-2219: ₹23.60
>    - Fee above your fee card: 405-2227: ₹23.60
>    - Fee above your fee card: 405-2235: ₹23.60
>    - and 50 smaller items, ₹1,180 together. Reply and we will send every one with its rows.
> 3. What reached your bank. ₹1,99,858.14 of the ₹1,99,858.14 paid out reached your bank. Nothing is missing. 
>
> The detail
>
> What Amazon should have paid, and what it paid
>
> We read 640 orders: 630 with payments, 10 shipped and not paid.
>
> - Going by your fee card, the orders that have had time to be paid should have brought ₹2,04,988.03.
> - Amazon paid ₹1,99,858.14.
> - That is ₹5,129.89 less than the card says. It is made up of these lines:
>   - orders not paid at all: ₹3,218.89
>   - fees above your fee card (a fee charged twice shows here), with the GST on them: ₹1,888
>   - tax collected at source above your rate: ₹23
>   - Not explained by any finding: ₹0
> - The payouts announced are ₹1,99,858.14.
>
> Each item to raise, with the rows behind it
>
> - Not paid: 405-2135: ₹449.30. Ordered on 2026-10-12, 65 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹449.30: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2327: ₹449.30. Ordered on 2026-10-18, 59 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹449.30: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2519: ₹449.30. Ordered on 2026-10-24, 53 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹449.30: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2007: ₹334.66. Ordered on 2026-10-08, 69 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹334.66: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2199: ₹334.66. Ordered on 2026-10-14, 63 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹334.66: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2391: ₹334.66. Ordered on 2026-10-20, 57 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹334.66: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2583: ₹334.66. Ordered on 2026-10-26, 51 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹334.66: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2071: ₹177.45. Ordered on 2026-10-10, 67 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹177.45: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2263: ₹177.45. Ordered on 2026-10-16, 61 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹177.45: the sale, less the fees and the tax collected at source at your rate.
> - Not paid: 405-2455: ₹177.45. Ordered on 2026-10-22, 55 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹177.45: the sale, less the fees and the tax collected at source at your rate.
> - Fee above your fee card: 405-2003: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6001 Order 405-2003.
> - Fee above your fee card: 405-2011: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6002 Order 405-2011.
> - Fee above your fee card: 405-2019: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6002 Order 405-2019.
> - Fee above your fee card: 405-2027: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6003 Order 405-2027.
> - Fee above your fee card: 405-2035: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6001 Order 405-2035.
> - Fee above your fee card: 405-2043: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6002 Order 405-2043.
> - Fee above your fee card: 405-2051: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6003 Order 405-2051.
> - Fee above your fee card: 405-2059: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6003 Order 405-2059.
> - Fee above your fee card: 405-2067: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6001 Order 405-2067.
> - Fee above your fee card: 405-2075: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6002 Order 405-2075.
> - Fee above your fee card: 405-2083: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6003 Order 405-2083.
> - Fee above your fee card: 405-2091: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6003 Order 405-2091.
> - Fee above your fee card: 405-2099: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6001 Order 405-2099.
> - Fee above your fee card: 405-2107: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6002 Order 405-2107.
> - Fee above your fee card: 405-2115: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6003 Order 405-2115.
> - Fee above your fee card: 405-2123: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6003 Order 405-2123.
> - Fee above your fee card: 405-2131: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6001 Order 405-2131.
> - Fee above your fee card: 405-2139: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6002 Order 405-2139.
> - Fee above your fee card: 405-2147: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6003 Order 405-2147.
> - Fee above your fee card: 405-2155: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6001 Order 405-2155.
> - Fee above your fee card: 405-2163: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6001 Order 405-2163.
> - Fee above your fee card: 405-2171: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6002 Order 405-2171.
> - Fee above your fee card: 405-2179: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6003 Order 405-2179.
> - Fee above your fee card: 405-2187: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6001 Order 405-2187.
> - Fee above your fee card: 405-2195: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6001 Order 405-2195.
> - Fee above your fee card: 405-2203: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6002 Order 405-2203.
> - Fee above your fee card: 405-2211: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6003 Order 405-2211.
> - Fee above your fee card: 405-2219: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-6001 Order 405-2219.
> - Fee above your fee card: 405-2227: ₹23.60. Charged above the fee card: commission ₹57.50 against ₹37.50, with the GST on the difference. The order settled ₹153.60 where the card gives ₹177.20. Rows: S-6002 Order 405-2227.
> - Fee above your fee card: 405-2235: ₹23.60. Charged above the fee card: commission ₹68 against ₹48, with the GST on the difference. The order settled ₹310.66 where the card gives ₹334.26. Rows: S-6002 Order 405-2235.
> - and 50 smaller items, ₹1,180 together, which this message leaves out so that it can be read. Reply and we will send every one with its rows.
>
> For your CA to look at
>
> The tax collected at source differs from the rate your CA gave us on these orders. This is information from the files, not a claim, and we neither file nor advise on tax.
>
> - Tax collected at source differs: 405-2050: ₹2.50. Tax collected at source is ₹5 against ₹2.50 at the rate you gave. For your CA to look at; it is not a claim.
> - Tax collected at source differs: 405-2150: ₹5. Tax collected at source is ₹10 against ₹5 at the rate you gave. For your CA to look at; it is not a claim.
> - Tax collected at source differs: 405-2250: ₹4. Tax collected at source is ₹8 against ₹4 at the rate you gave. For your CA to look at; it is not a claim.
> - Tax collected at source differs: 405-2350: ₹2.50. Tax collected at source is ₹5 against ₹2.50 at the rate you gave. For your CA to look at; it is not a claim.
> - Tax collected at source differs: 405-2450: ₹5. Tax collected at source is ₹10 against ₹5 at the rate you gave. For your CA to look at; it is not a claim.
> - Tax collected at source differs: 405-2550: ₹4. Tax collected at source is ₹8 against ₹4 at the rate you gave. For your CA to look at; it is not a claim.
>
> Tax collected at source in the payment rows: ₹2,439. Tax deducted at source: ₹241.60. Your CA ties these to your returns.
>
> What each product earns
>
> - Assam leaf tea 250 g (TEA-ASSAM-01): 211 sold and paid, 0 returned, 3 shipped and not paid (405-2135, 405-2327, 405-2519). Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted. Taxable revenue after returns ₹1,05,500, fees ₹29,269.90, advertising ₹0, left after both ₹76,230.10. Product cost ₹63,300, margin ₹12,930.10, 12.26 percent of revenue. Orders: 405-2000, 405-2003, 405-2006, 405-2009, 405-2012, 405-2015, 405-2018, 405-2021, 405-2024, 405-2027, 405-2030, 405-2033, 405-2036, 405-2039, 405-2042, 405-2045, 405-2048, 405-2051, 405-2054, 405-2057, 405-2060, 405-2063, 405-2066, 405-2069, 405-2072, 405-2075, 405-2078, 405-2081, 405-2084, 405-2087, 405-2090, 405-2093, 405-2096, 405-2099, 405-2102, 405-2105, 405-2108, 405-2111, 405-2114, 405-2117, 405-2120, 405-2123, 405-2126, 405-2129, 405-2132, 405-2138, 405-2141, 405-2144, 405-2147, 405-2150, 405-2153, 405-2156, 405-2159, 405-2162, 405-2165, 405-2168, 405-2171, 405-2174, 405-2177, 405-2180, 405-2183, 405-2186, 405-2189, 405-2192, 405-2195, 405-2198, 405-2201, 405-2204, 405-2207, 405-2210, 405-2213, 405-2216, 405-2219, 405-2222, 405-2225, 405-2228, 405-2231, 405-2234, 405-2237, 405-2240, 405-2243, 405-2246, 405-2249, 405-2252, 405-2255, 405-2258, 405-2261, 405-2264, 405-2267, 405-2270, 405-2273, 405-2276, 405-2279, 405-2282, 405-2285, 405-2288, 405-2291, 405-2294, 405-2297, 405-2300, 405-2303, 405-2306, 405-2309, 405-2312, 405-2315, 405-2318, 405-2321, 405-2324, 405-2330, 405-2333, 405-2336, 405-2339, 405-2342, 405-2345, 405-2348, 405-2351, 405-2354, 405-2357, 405-2360, 405-2363, 405-2366, 405-2369, 405-2372, 405-2375, 405-2378, 405-2381, 405-2384, 405-2387, 405-2390, 405-2393, 405-2396, 405-2399, 405-2402, 405-2405, 405-2408, 405-2411, 405-2414, 405-2417, 405-2420, 405-2423, 405-2426, 405-2429, 405-2432, 405-2435, 405-2438, 405-2441, 405-2444, 405-2447, 405-2450, 405-2453, 405-2456, 405-2459, 405-2462, 405-2465, 405-2468, 405-2471, 405-2474, 405-2477, 405-2480, 405-2483, 405-2486, 405-2489, 405-2492, 405-2495, 405-2498, 405-2501, 405-2504, 405-2507, 405-2510, 405-2513, 405-2516, 405-2522, 405-2525, 405-2528, 405-2531, 405-2534, 405-2537, 405-2540, 405-2543, 405-2546, 405-2549, 405-2552, 405-2555, 405-2558, 405-2561, 405-2564, 405-2567, 405-2570, 405-2573, 405-2576, 405-2579, 405-2582, 405-2585, 405-2588, 405-2591, 405-2594, 405-2597, 405-2600, 405-2603, 405-2606, 405-2609, 405-2612, 405-2615, 405-2618, 405-2621, 405-2624, 405-2627, 405-2630, 405-2633, 405-2636, 405-2639.
> - Masala chai blend 200 g (TEA-CHAI-03): 210 sold and paid, 0 returned, 3 shipped and not paid (405-2071, 405-2263, 405-2455). Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted. Taxable revenue after returns ₹52,500, fees ₹24,797.70, advertising ₹0, left after both ₹27,702.30. Product cost ₹31,500, margin -₹3,797.70, -7.23 percent of revenue. Orders: 405-2002, 405-2005, 405-2008, 405-2011, 405-2014, 405-2017, 405-2020, 405-2023, 405-2026, 405-2029, 405-2032, 405-2035, 405-2038, 405-2041, 405-2044, 405-2047, 405-2050, 405-2053, 405-2056, 405-2059, 405-2062, 405-2065, 405-2068, 405-2074, 405-2077, 405-2080, 405-2083, 405-2086, 405-2089, 405-2092, 405-2095, 405-2098, 405-2101, 405-2104, 405-2107, 405-2110, 405-2113, 405-2116, 405-2119, 405-2122, 405-2125, 405-2128, 405-2131, 405-2134, 405-2137, 405-2140, 405-2143, 405-2146, 405-2149, 405-2152, 405-2155, 405-2158, 405-2161, 405-2164, 405-2167, 405-2170, 405-2173, 405-2176, 405-2179, 405-2182, 405-2185, 405-2188, 405-2191, 405-2194, 405-2197, 405-2200, 405-2203, 405-2206, 405-2209, 405-2212, 405-2215, 405-2218, 405-2221, 405-2224, 405-2227, 405-2230, 405-2233, 405-2236, 405-2239, 405-2242, 405-2245, 405-2248, 405-2251, 405-2254, 405-2257, 405-2260, 405-2266, 405-2269, 405-2272, 405-2275, 405-2278, 405-2281, 405-2284, 405-2287, 405-2290, 405-2293, 405-2296, 405-2299, 405-2302, 405-2305, 405-2308, 405-2311, 405-2314, 405-2317, 405-2320, 405-2323, 405-2326, 405-2329, 405-2332, 405-2335, 405-2338, 405-2341, 405-2344, 405-2347, 405-2350, 405-2353, 405-2356, 405-2359, 405-2362, 405-2365, 405-2368, 405-2371, 405-2374, 405-2377, 405-2380, 405-2383, 405-2386, 405-2389, 405-2392, 405-2395, 405-2398, 405-2401, 405-2404, 405-2407, 405-2410, 405-2413, 405-2416, 405-2419, 405-2422, 405-2425, 405-2428, 405-2431, 405-2434, 405-2437, 405-2440, 405-2443, 405-2446, 405-2449, 405-2452, 405-2458, 405-2461, 405-2464, 405-2467, 405-2470, 405-2473, 405-2476, 405-2479, 405-2482, 405-2485, 405-2488, 405-2491, 405-2494, 405-2497, 405-2500, 405-2503, 405-2506, 405-2509, 405-2512, 405-2515, 405-2518, 405-2521, 405-2524, 405-2527, 405-2530, 405-2533, 405-2536, 405-2539, 405-2542, 405-2545, 405-2548, 405-2551, 405-2554, 405-2557, 405-2560, 405-2563, 405-2566, 405-2569, 405-2572, 405-2575, 405-2578, 405-2581, 405-2584, 405-2587, 405-2590, 405-2593, 405-2596, 405-2599, 405-2602, 405-2605, 405-2608, 405-2611, 405-2614, 405-2617, 405-2620, 405-2623, 405-2626, 405-2629, 405-2632, 405-2635, 405-2638.
> - Green tea 100 g (TEA-GREEN-02): 209 sold and paid, 0 returned, 4 shipped and not paid (405-2007, 405-2199, 405-2391, 405-2583). Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted. Taxable revenue after returns ₹83,600, fees ₹28,481.66, advertising ₹0, left after both ₹55,118.34. Product cost ₹50,160, margin ₹4,958.34, 5.93 percent of revenue. Orders: 405-2001, 405-2004, 405-2010, 405-2013, 405-2016, 405-2019, 405-2022, 405-2025, 405-2028, 405-2031, 405-2034, 405-2037, 405-2040, 405-2043, 405-2046, 405-2049, 405-2052, 405-2055, 405-2058, 405-2061, 405-2064, 405-2067, 405-2070, 405-2073, 405-2076, 405-2079, 405-2082, 405-2085, 405-2088, 405-2091, 405-2094, 405-2097, 405-2100, 405-2103, 405-2106, 405-2109, 405-2112, 405-2115, 405-2118, 405-2121, 405-2124, 405-2127, 405-2130, 405-2133, 405-2136, 405-2139, 405-2142, 405-2145, 405-2148, 405-2151, 405-2154, 405-2157, 405-2160, 405-2163, 405-2166, 405-2169, 405-2172, 405-2175, 405-2178, 405-2181, 405-2184, 405-2187, 405-2190, 405-2193, 405-2196, 405-2202, 405-2205, 405-2208, 405-2211, 405-2214, 405-2217, 405-2220, 405-2223, 405-2226, 405-2229, 405-2232, 405-2235, 405-2238, 405-2241, 405-2244, 405-2247, 405-2250, 405-2253, 405-2256, 405-2259, 405-2262, 405-2265, 405-2268, 405-2271, 405-2274, 405-2277, 405-2280, 405-2283, 405-2286, 405-2289, 405-2292, 405-2295, 405-2298, 405-2301, 405-2304, 405-2307, 405-2310, 405-2313, 405-2316, 405-2319, 405-2322, 405-2325, 405-2328, 405-2331, 405-2334, 405-2337, 405-2340, 405-2343, 405-2346, 405-2349, 405-2352, 405-2355, 405-2358, 405-2361, 405-2364, 405-2367, 405-2370, 405-2373, 405-2376, 405-2379, 405-2382, 405-2385, 405-2388, 405-2394, 405-2397, 405-2400, 405-2403, 405-2406, 405-2409, 405-2412, 405-2415, 405-2418, 405-2421, 405-2424, 405-2427, 405-2430, 405-2433, 405-2436, 405-2439, 405-2442, 405-2445, 405-2448, 405-2451, 405-2454, 405-2457, 405-2460, 405-2463, 405-2466, 405-2469, 405-2472, 405-2475, 405-2478, 405-2481, 405-2484, 405-2487, 405-2490, 405-2493, 405-2496, 405-2499, 405-2502, 405-2505, 405-2508, 405-2511, 405-2514, 405-2517, 405-2520, 405-2523, 405-2526, 405-2529, 405-2532, 405-2535, 405-2538, 405-2541, 405-2544, 405-2547, 405-2550, 405-2553, 405-2556, 405-2559, 405-2562, 405-2565, 405-2568, 405-2571, 405-2574, 405-2577, 405-2580, 405-2586, 405-2589, 405-2592, 405-2595, 405-2598, 405-2601, 405-2604, 405-2607, 405-2610, 405-2613, 405-2616, 405-2619, 405-2622, 405-2625, 405-2628, 405-2631, 405-2634, 405-2637.
>
> Together the products left ₹1,59,050.74 after fees and advertising, and the products with a cost on file earned a margin of ₹14,090.74.
>
> Margin here is before income tax. GST on sales is taken out of revenue, and GST on marketplace fees counts as a cost only if you told us you do not claim input credit on it. Tax collected and deducted at source is shown above and is not a cost.
>
> If you would like every order's own line, reply and we will send the order table as a spreadsheet. If any finding has an explanation, such as a cash order or a claim you already raised, tell us the order and we will note it. When money comes back on a finding, tell us the amount, the date and the marketplace's reference.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk
