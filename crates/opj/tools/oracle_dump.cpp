// Test tool only, never part of the build: dumps what liborigin reads from an .opj in the
// canonical line format that crates/opj/examples/oracle_dump.rs prints for our own decoding.
// Built and run by tools/oracle.sh against a local clone of liborigin; links its sources.
#include "OriginFile.h"
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

using namespace Origin;

static std::string esc(const std::string &s)
{
    std::string o;
    char b[8];
    for (unsigned char c : s) {
        if (c == '\\') o += "\\\\";
        else if (c < 0x20 || c >= 0x7f) { snprintf(b, sizeof b, "\\x%02x", c); o += b; }
        else o += (char)c;
    }
    return o;
}

struct Hash {
    uint64_t h = 1469598103934665603ULL;
    void byte(unsigned char c) { h ^= c; h *= 1099511628211ULL; }
    void num(double d) { uint64_t u; memcpy(&u, &d, 8); byte('N'); for (int i = 0; i < 8; i++) byte((u >> (8 * i)) & 0xff); }
    void str(const std::string &s) { byte('S'); for (unsigned char c : s) byte(c); byte(0); }
};

static const char *desig(SpreadColumn::ColumnType t)
{
    switch (t) {
    case SpreadColumn::X: return "X";
    case SpreadColumn::Y: return "Y";
    case SpreadColumn::Z: return "Z";
    case SpreadColumn::XErr: return "XE";
    case SpreadColumn::YErr: return "YE";
    case SpreadColumn::Label: return "L";
    default: return "N";
    }
}

static bool full = false;
#include <set>
static std::set<std::string> printedGraphs;
static std::set<std::string> seenInTree;
static unsigned long long bits(double d) { uint64_t u; memcpy(&u, &d, 8); return u; }

static void dumpSheet(const std::string &book, size_t i, size_t nsheets, const std::string &sname,
                      const std::vector<SpreadColumn> &cols)
{
    printf("SHEET\t%s\t%zu\t%s\n", esc(book).c_str(), i, nsheets > 1 ? esc(sname).c_str() : "");
    std::string order;
    for (const SpreadColumn &c : cols) {
        Hash h;
        for (const variant &v : c.data) {
            if (v.type() == variant::V_DOUBLE) h.num(v.as_double());
            else h.str(v.as_string());
        }
        printf("COL\t%s\t%zu\t%s\t%s\t%s\t%s\t%s\t%zu\t%016llx\n", esc(book).c_str(), i,
               esc(c.name).c_str(), desig(c.type), esc(c.longName).c_str(), esc(c.units).c_str(),
               esc(c.comment).c_str(), c.data.size(), (unsigned long long)h.h);
        if (full) {
            size_t r = 0;
            for (const variant &v : c.data) {
                if (v.type() == variant::V_DOUBLE) {
                    uint64_t u; double d = v.as_double(); memcpy(&u, &d, 8);
                    printf("CELL\t%s\t%zu\t%s\t%zu\tN%016llx\n", esc(book).c_str(), i, esc(c.name).c_str(), r, (unsigned long long)u);
                } else {
                    printf("CELL\t%s\t%zu\t%s\t%zu\tS%s\n", esc(book).c_str(), i, esc(c.name).c_str(), r, esc(v.as_string()).c_str());
                }
                r++;
            }
        }
        order += c.name + ",";
    }
    printf("ORDER\t%s\t%zu\t%s\n", esc(book).c_str(), i, esc(order).c_str());
}

static const char *kindName(ProjectNode::NodeType t)
{
    switch (t) {
    case ProjectNode::SpreadSheet: case ProjectNode::Excel: return "book";
    case ProjectNode::Matrix: return "matrix";
    case ProjectNode::Graph: case ProjectNode::Graph3D: return "graph";
    case ProjectNode::Note: return "note";
    default: return "folder";
    }
}

static void walk(const tree<ProjectNode> &t, tree<ProjectNode>::iterator_base it, const std::string &path)
{
    for (auto c = t.begin(it); c != t.end(it); ++c) {
        std::string p = path + "/" + std::string(c->name.c_str());
        if ((c->type == ProjectNode::Graph || c->type == ProjectNode::Graph3D) && !printedGraphs.count(c->name)) continue;
        printf("TREE\t%s\t%s\n", esc(p).c_str(), kindName(c->type));
        if (c->type != ProjectNode::Folder) seenInTree.insert(std::string(kindName(c->type)) + ":" + std::string(c->name.c_str()));
        if (c->type == ProjectNode::Folder) walk(t, c, p);
    }
}

static std::string stripRef(const std::string &s)
{
    // T_Book1, E_Book1@2, M_Matrix1, F_f -> Book1
    if (s.size() > 2 && s[1] == '_') {
        std::string r = s.substr(2);
        auto at = r.find('@');
        if (at != std::string::npos) r.resize(at);
        return r;
    }
    return s;
}

int main(int argc, char **argv)
{
    if (argc < 2) return 2;
    std::string file = argv[argc - 1];
    if (argc > 2 && std::string(argv[1]) == "--full") full = true;
    OriginFile f(file);
    if (!f.parse()) { printf("PARSEFAIL\n"); return 1; }
    for (size_t s = 0; s < f.spreadCount(); s++) {
        SpreadSheet &sp = f.spread(s);
        printf("BOOK\t%s\t%s\t1\n", esc(sp.name).c_str(), esc(sp.label).c_str());
        dumpSheet(sp.name, 0, 1, "", sp.columns);
    }
    for (size_t e = 0; e < f.excelCount(); e++) {
        Excel &ex = f.excel(e);
        // liborigin sizes the sheet list by the largest layer index and leaves unused slots
        // empty (an empty slot 0 when layers are numbered from 1). Empty sheets are dropped on
        // both sides, so only sheets that hold columns are compared.
        size_t used = 0;
        for (const SpreadSheet &sh : ex.sheets) if (!sh.columns.empty()) used++;
        printf("BOOK\t%s\t%s\t%zu\n", esc(ex.name).c_str(), esc(ex.label).c_str(), used);
        size_t k = 0;
        for (size_t i = 0; i < ex.sheets.size(); i++)
            if (!ex.sheets[i].columns.empty()) dumpSheet(ex.name, k++, used, ex.sheets[i].name, ex.sheets[i].columns);
    }
    for (size_t m = 0; m < f.matrixCount(); m++) {
        Matrix &mx = f.matrix(m);
        // A matrix whose dataset has no window (objectID stays -1) has no layer header, so its
        // shape is unknown (liborigin keeps the 8x8 constructor default). Not comparable.
        if (mx.objectID < 0) continue;
        printf("MATRIX\t%s\t%s\t%zu\n", esc(mx.name).c_str(), esc(mx.label).c_str(), mx.sheets.size());
        for (size_t i = 0; i < mx.sheets.size(); i++) {
            MatrixSheet &sh = mx.sheets[i];
            Hash h;
            for (double d : sh.data) h.num(d);
            printf("MSHEET\t%s\t%zu\t%s\t%zu\t%zu\t%zu\t%016llx\t%016llx\t%016llx\t%016llx\t%016llx\n", esc(mx.name).c_str(), i,
                   mx.sheets.size() > 1 ? esc(sh.name).c_str() : "", (size_t)sh.rowCount, (size_t)sh.columnCount,
                   sh.data.size(), (unsigned long long)h.h, bits(sh.coordinates[3]), bits(sh.coordinates[1]), bits(sh.coordinates[2]), bits(sh.coordinates[0]));
        }
    }
    for (size_t n = 0; n < f.noteCount(); n++) {
        Note &nt = f.note(n);
        printf("NOTE\t%s\t%s\n", esc(nt.name).c_str(), esc(nt.text).c_str());
    }
    for (size_t g = 0; g < f.graphCount(); g++) {
        Graph &gr = f.graph(g);
        // Only what the model can hold: ordinary 2D graphs with a known resolution, scales
        // from the model's list, and plots of the supported kinds (see crates/opj/src/graph.rs).
        if (gr.isLayout || gr.dpiX == 0) continue;
        bool skip = false;
        for (GraphLayer &ly : gr.layers) {
            int xs = (int)ly.xAxis.scale, ys = (int)ly.yAxis.scale;
            auto okScale = [](int s) { return s == 0 || s == 1 || s == 2 || s == 4 || s == 7 || s == 8; };
            if (!okScale(xs) || !okScale(ys)) skip = true;
            for (GraphCurve &cu : ly.curves) {
                int t = (int)cu.type;
                if ((t >= 101 && t <= 192) || (t >= 210 && t <= 212) || t == 225 || (t >= 236 && t <= 242) || t == 245) skip = true;
            }
        }
        if (skip) continue;
        printedGraphs.insert(gr.name);
        double k = 72.0 / gr.dpiX;
        printf("GRAPH\t%s\t%s\t%zu\t%016llx\t%016llx\n", esc(gr.name).c_str(), esc(gr.label).c_str(), gr.layers.size(),
               bits(gr.width * k), bits(gr.height * k));
        for (size_t l = 0; l < gr.layers.size(); l++) {
            GraphLayer &ly = gr.layers[l];
            std::vector<GraphCurve *> cs;
            for (GraphCurve &cu : ly.curves) {
                int t = (int)cu.type;
                auto sheetRef = [](const std::string &n) { return n.size() > 2 && (n[0] == 'T' || n[0] == 'E') && n[1] == '_'; };
                // Plots of worksheet columns only (not of matrices or functions).
                bool xok = cu.xDataName.empty() || sheetRef(cu.xDataName);
                if ((t == 200 || t == 201 || t == 202 || t == 203 || t == 204 || t == 215) && sheetRef(cu.dataName) && xok) cs.push_back(&cu);
            }
            const Rect &r = ly.clientRect;
            std::string xt = ly.xAxis.formatAxis[0].label.shown ? ly.xAxis.formatAxis[0].label.text.c_str() : "";
            std::string yt = ly.yAxis.formatAxis[0].label.shown ? ly.yAxis.formatAxis[0].label.text.c_str() : "";
            printf("LAYER\t%s\t%zu\t%016llx\t%016llx\t%d\t%016llx\t%016llx\t%d\t%zu\t%016llx\t%016llx\t%016llx\t%016llx\t%s\t%s\n", esc(gr.name).c_str(), l,
                   bits(ly.xAxis.min), bits(ly.xAxis.max), (int)ly.xAxis.scale, bits(ly.yAxis.min), bits(ly.yAxis.max), (int)ly.yAxis.scale,
                   cs.size(), bits(r.left * k), bits(r.top * k), bits((double)(r.right - r.left) * k), bits((double)(r.bottom - r.top) * k),
                   esc(xt).c_str(), esc(yt).c_str());
            for (size_t c = 0; c < cs.size(); c++) {
                GraphCurve &cu = *cs[c];
                std::string yb = stripRef(cu.dataName);
                std::string xb = cu.xDataName.empty() ? yb : stripRef(cu.xDataName);
                printf("CURVE\t%s\t%zu\t%zu\t%d\t%s\t%s\t%s\t%s\n", esc(gr.name).c_str(), l, c, (int)cu.type,
                       esc(yb).c_str(), esc(cu.yColumnName).c_str(), esc(cu.xColumnName.empty() ? "" : xb).c_str(), esc(cu.xColumnName).c_str());
            }
        }
    }
    const tree<ProjectNode> *t = f.project();
    if (t) {
        walk(*t, t->begin(), "");
        // Windows the tree does not list (and datasets with no window at all) are shown under
        // the root folder by us; print them the same way here.
        std::string root = "/" + std::string(t->begin(t->begin())->name.c_str());
        auto extra = [&](const char *kind, const std::string &name) {
            if (!seenInTree.count(std::string(kind) + ":" + name)) printf("TREE\t%s/%s\t%s\n", esc(root).c_str(), esc(name.c_str()).c_str(), kind);
        };
        for (size_t s = 0; s < f.spreadCount(); s++) extra("book", f.spread(s).name);
        for (size_t e = 0; e < f.excelCount(); e++) extra("book", f.excel(e).name);
        for (size_t m = 0; m < f.matrixCount(); m++) if (f.matrix(m).objectID >= 0) extra("matrix", f.matrix(m).name);
        for (size_t g = 0; g < f.graphCount(); g++) if (printedGraphs.count(f.graph(g).name)) extra("graph", f.graph(g).name);
    }
    return 0;
}
