#!/usr/bin/env python3

#
# SPDX-FileCopyrightText: 2025 Tommaso Fontana
#
# SPDX-License-Identifier: Apache-2.0 OR MIT
#

"""
Plots comparative benchmark data (mean + confidence interval).

Usage:
    python3 plot_comp.py <file.tsv>
    python3 extract_comp_results.py | python3 plot_comp.py /dev/stdin
"""

import argparse
import os

import matplotlib.pyplot as plt
import numpy as np

parser = argparse.ArgumentParser()
parser.add_argument("file")
parser.add_argument("--output-dir", default=".", help="Directory for output SVG files")
parser.add_argument(
    "--read-word",
    default="u32",
    choices=["u16", "u32", "u64"],
    help="Read word size for plot titles (default: u32)",
)
parser.add_argument(
    "--write-word",
    default="u64",
    choices=["u16", "u32", "u64"],
    help="Write word size for plot titles (default: u64)",
)
args = parser.parse_args()

SUBSCRIPTS = str.maketrans("0123456789", "₀₁₂₃₄₅₆₇₈₉")

# Map bench code names to nice display labels
NICE_LABELS = {
    "unary": "Unary",
    "gamma": "γ",
    "delta": "δ",
    "omega": "ω",
    "vbytebe": "VByte(BE)",
    "vbytele": "VByte(LE)",
    "zeta3": "ζ₃ (tables)",
    "pi2": "π₂ (tables)",
}


def nice_label(code):
    """Return a display label for a code name."""
    if code in NICE_LABELS:
        return NICE_LABELS[code]
    # Parametric codes: zeta_3 → ζ₃, pi_2 → π₂, rice_3 → Rice(3), etc.
    for prefix, symbol in [("zeta_", "ζ"), ("pi_", "π")]:
        if code.startswith(prefix):
            return symbol + code[len(prefix) :].translate(SUBSCRIPTS)
    for prefix, name in [
        ("rice_", "Rice"),
        ("exgol_", "ExpGolomb"),
        ("gol_", "Golomb"),
    ]:
        if code.startswith(prefix):
            return "%s(%s)" % (name, code[len(prefix) :])
    return code


with open(args.file) as f:
    data = f.read().splitlines()
header = [x.strip() for x in data[0].split("\t")]

data = [dict(zip(header, [x.strip() for x in line.split("\t")])) for line in data[1:]]


def create_plot(operations, title):
    # Keep one x position per code, ordered by its fastest available result.
    best_mean = {}
    for row in operations:
        code = row["code"]
        mean = float(row["mean"])
        best_mean[code] = min(best_mean.get(code, mean), mean)
    codes = sorted(best_mean, key=best_mean.get)
    positions = {code: i for i, code in enumerate(codes)}

    # Set up the plot
    fig, ax = plt.subplots(figsize=(15, 8))

    # Calculate positions for bars
    x = np.arange(len(codes))
    width = 0.35

    for endian, label, offset, color in [
        ("LE", "Little Endian", -width / 2, "C0"),
        ("BE", "Big Endian", width / 2, "C1"),
    ]:
        rows = [row for row in operations if row["endian"] == endian]
        if not rows:
            continue
        xs = [positions[row["code"]] + offset for row in rows]
        means, lower, upper = np.array(
            [(row["mean"], row["cilower"], row["ciupper"]) for row in rows],
            dtype=float,
        ).T
        ax.errorbar(
            xs, means, yerr=(means - lower, upper - means),
            fmt=".", color=color, label=label, capsize=5, capthick=1, markersize=8,
        )
        for xpos, mean, high in zip(xs, means, upper):
            ax.text(
                xpos, high + 0.1, f"{mean:.3f}",
                rotation=90, ha="center", va="bottom",
            )

    # Customize the plot
    ax.set_ylabel("Time (ns)")
    ax.set_title(f"{title}")
    ax.set_xticks(x)
    ax.set_xticklabels([nice_label(c) for c in codes], rotation=45, ha="right")
    ax.legend()

    # Add a light gray background grid
    ax.set_axisbelow(True)
    ax.yaxis.grid(True, color="gray", linestyle="--", alpha=0.2)

    y_min, y_max = ax.get_ylim()
    ax.set_ylim(y_min, y_max * 1.1)  # Make space for the written labels

    # Adjust layout to prevent label cutoff
    plt.tight_layout()

    return fig


for op_val, dist_val, word, dist_label, filename in [
    (
        "read",
        "implied",
        args.read_word,
        "implied distribution",
        "read_implied_performance.svg",
    ),
    (
        "write",
        "implied",
        args.write_word,
        "implied distribution",
        "write_implied_performance.svg",
    ),
    (
        "read",
        "univ",
        args.read_word,
        "universal Zipf distribution ≈1/x (first billion integers)",
        "read_univ_performance.svg",
    ),
    (
        "write",
        "univ",
        args.write_word,
        "universal Zipf distribution ≈1/x (first billion integers)",
        "write_univ_performance.svg",
    ),
]:
    title = "%s (%s %s word) on %s" % (op_val.capitalize(), word, op_val, dist_label)
    ops = [d for d in data if d["op"] == op_val and d["dist"] == dist_val]
    if not ops:
        continue
    fig = create_plot(ops, title)
    fig.savefig(os.path.join(args.output_dir, filename), dpi=300, bbox_inches="tight")


plt.close("all")
