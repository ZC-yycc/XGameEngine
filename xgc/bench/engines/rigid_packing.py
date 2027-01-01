"""混合刚体的主线程边界与并发任务区间。全部时长单位为纳秒。"""
import json
from statistics import median

from frame_phases import WARM


def phases(record, outer_ns, count, threads):
    size = (count + 1) * 96
    if record["requested_bytes"] != size or record["previous_bytes"] not in (0, size):
        raise ValueError("混合刚体实例字节数不符")
    resized, dispatch, joined = (record[k] for k in ("resized_ns", "dispatch_ns", "joined_ns"))
    if not 0 <= resized <= dispatch <= joined <= outer_ns:
        raise ValueError("分组打包超出包围盒计时")
    # 实例按 i % 3 分配，余下的动态实例依次进入前两组，第一组再加接影墙。
    each, tail = divmod(count, 3)
    groups = [each + (i < tail) + (i == 0) for i in range(3)]
    expected = [min(1024, n-i) for n in groups for i in range(0, n, 1024)]
    tasks = record["tasks"]
    if [n for _, n, *_ in tasks] != expected:
        raise ValueError("分组刚体任务数量或模型尾段不符")
    previous = [dispatch] * threads
    busy = fill = 0
    for worker, _, start, written, end in sorted(tasks, key=lambda task: task[2]):
        if not (0 <= worker < threads and previous[worker] <= start <= written <= end <= joined):
            raise ValueError("工作线程越界、同线程任务重叠或区间逆序")
        previous[worker] = end
        busy += end - start
        fill += written - start
    first, last = min(t[2] for t in tasks), max(previous)
    # 前五项依次为调用线程上的相邻区间。并行工作总量可超过墙钟，单独列出。
    return (resized, dispatch-resized, first-dispatch, last-first, joined-last,
            fill, busy-fill, sum(t > dispatch for t in previous))


def task_coverage(tasks, threads):
    """在首任务开始到末任务结束内，每个线程上的五段墙钟总和。输入已由 phases 核验。"""
    first = min(t[2] for t in tasks)
    last = max(t[4] for t in tasks)
    lanes = [[] for _ in range(threads)]
    for worker, _, start, written, end in tasks:
        lanes[worker].append((start, written, end))
    lead = fill = merge = gaps = tail = 0
    for lane in lanes:
        if not lane:
            # 本轮没有收到任务，整段都在首次开始之前。
            lead += last - first
            continue
        lane.sort()
        previous = lane[0][0]
        lead += previous - first
        for start, written, end in lane:
            gaps += start - previous
            fill += written - start
            merge += end - written
            previous = end
        tail += last - previous
    return lead, fill, merge, gaps, tail


def _runs(source):
    head, *rows = map(json.loads, source.read_text(encoding="utf8").splitlines())
    for row in rows:
        if "round" not in row:
            continue
        if "packing" not in row or head["threads"] != 8 or head["models"] != 3:
            raise ValueError("缺少八线程、三模型刚体打包记录")
        records = row["packing"]
        data = [phases(r, steps[0], head["bodies"], head["threads"])
                for r, (steps, _) in zip(records, row["shadow_steps"], strict=True)]
        if records[0]["previous_bytes"]:
            raise ValueError("首帧没有从空缓冲开始")
        if len(records) != WARM + len(row["frame_us"]):
            raise ValueError("打包记录预热或测量帧数不符")
        yield row["side"], row["round"], row["frame_us"], records, data


def samples(source):
    for side, number, frames, records, data in _runs(source):
        yield side, number, frames, records[WARM:], data[WARM:]


def task_counters(record, prior):
    """同一进程内按工作线程和任务起点排序。各通道均为累计值，不能跨线程相减。"""
    jobs = record["tasks"]
    counters = record.get("clocks", [])
    if not jobs or len(jobs) != len(counters):
        raise ValueError("任务的工作线程计数不完整")
    total = [0, 0, 0]
    span = 0
    busiest = {}
    for job, clock in sorted(zip(jobs, counters, strict=True), key=lambda pair: pair[0][2]):
        worker, _, start, _, end = job
        if (len(clock) != 2 or any(len(point) != 3 or
                any(type(v) is not int or v < 0 for v in point) for point in clock)):
            raise ValueError("工作线程计数格式不符")
        before, after = clock
        for i, (a, b, c) in enumerate(zip(prior.get(worker, (0, 0, 0)), before, after, strict=True)):
            if not a <= b <= c:
                raise ValueError("同一工作线程累计计数倒退")
            total[i] += c-b
        prior[worker] = after
        span += end-start
        busiest[worker] = busiest.get(worker, 0) + end-start
    return span, max(busiest.values()), *total


def task_clocks(source):
    """返回每帧并行任务时长和、最忙线程任务时长、并行任务周期和、内核时间和用户时间。"""
    results = {}
    for side, number, frames, records, _ in _runs(source):
        prior = {}
        # 预热不参与汇总，但仍属于同一进程和线程池，累计值必须连续。
        counters = [task_counters(record, prior) for record in records]
        series = results.setdefault(side, [])
        for i, (wall, data) in enumerate(zip(frames, counters[WARM:], strict=True)):
            series.append((number, i, wall, data))
    return results


def report_task_clocks(source):
    for name, cases in task_clocks(source).items():
        for late in (False, True):
            group = [data for _, _, wall, data in cases if (60*wall > 10**6) == late]
            if group:
                print(name, "超期" if late else "按时", len(group),
                      "并行任务合计及最忙线程中位 ms、百万周期中位、内核与用户累计 ms",
                      [round(median(x)/1e6 if i < 3 else sum(x)/1e4, 5)
                       for i, x in enumerate(zip(*group, strict=True))])


def cascade_cost(records, bodies, outer_ns, hidden):
    """按刚体投射体原序，拆开段盒准备、筛选、压实槽号与设备写入。"""
    if len(records) != 4 or sum(r[0] for r in records) != hidden:
        raise ValueError("级联数量或总剔除数错误")
    prep = select = encode = upload = size = prior = 0
    for row in records:
        culled, runs, written, start, ready, filled, end = row
        if (any(type(n) is not int or n < 0 for n in row) or not prior <= start <= ready <= filled <= end <= outer_ns
                or culled > bodies or (runs and (runs <= 3 or written != 4*(bodies-culled)))
                or (not runs and (written or end != ready))):
            raise ValueError("级联计时区间或索引数量错误")
        prep += start-prior
        select += ready-start
        encode += filled-ready
        upload += end-filled
        size += written
        prior = end
    return prep, select, encode, upload, outer_ns-prior, size


def cascade_samples(source):
    head, *rows = map(json.loads, source.read_text(encoding="utf8").splitlines())
    if head["models"] != 3 or head["receivers"] != 1 or head["shadow_labels"][2] != "targets":
        raise ValueError("需要三模型与投影目标准备阶段")
    result = {}
    comparison = None
    for row in rows:
        if "round" not in row:
            continue
        frames = row["frame_us"]
        n = len(frames) + WARM
        if len(row["packing"]) != n or len(row["shadow_work"]) != n+16:
            raise ValueError("级联记录帧数错误")
        data = [cascade_cost(record.get("cascades", []), head["bodies"]+1, stages[2], hidden)
                for record, (stages, _), (_, hidden) in zip(row["packing"], row["shadow_steps"],
                                                             row["shadow_work"][:n], strict=True)]
        work = (row["shadow_work"], [[part[:3] for part in rec["cascades"]] for rec in row["packing"]])
        if comparison is not None and work != comparison:
            raise ValueError("逐帧级联投射量、区间数或索引字节改变")
        comparison = work
        result.setdefault(row["side"], []).extend(zip(frames, data[WARM:], strict=True))
    if set(result) != set(head["binaries"]) or any(len(v) != head["rounds"]*100 for v in result.values()):
        raise ValueError("级联轮次不完整")
    return result


def report_cascades(source):
    for name, samples in cascade_samples(source).items():
        for late in (False, True):
            group = [parts for us, parts in samples if (us*60 > 10**6) == late]
            if group:
                columns = [median(v) for v in zip(*group, strict=True)]
                print(name, "超期" if late else "按时", len(group),
                      "段盒和间隙、选取、编码、上传、其余中位微秒和索引字节",
                      [round(ns/1000, 2) for ns in columns[:-1]], columns[-1])


def report(source):
    print("主缓冲初始化、任务准备、派发到首任务、任务跨度、末任务到返回、"
          "并行写入与求盒总和、合并总和的中位 ms，参与线程中位数")
    grouped = {}
    for side, trial, frames, records, rows in samples(source):
        if len(frames) != len(rows):
            raise ValueError("帧数与任务记录不匹配")
        values = [median(xs) for xs in zip(*rows, strict=True)]
        print(side, trial, [round(t / 1e6, 4) for t in values[:-1]], values[-1],
              "需初始化帧数", sum(r["previous_bytes"] == 0 for r in records))
        # 按该进程整帧时间选最慢五帧，保持任务与整帧一一对应。合计先逐帧相加再取中位数。
        timed = [(us, *v[:5], sum(v[:5]), task_coverage(record["tasks"], 8))
                 for us, v, record in zip(frames, rows, records, strict=True)]
        all_rows, slow = grouped.setdefault(side, ([], []))
        all_rows.extend(timed)
        slow.extend(sorted(timed, key=lambda row: row[0])[-5:])
    for side, (all_rows, slow) in grouped.items():
        for label, block in (("全部", all_rows), ("各轮最慢五帧", slow)):
            frame, *parts, coverage = zip(*block, strict=True)
            print(side, label, len(block), "整帧、五段和合计中位 ms", median(frame) / 1e3,
                  [round(median(v) / 1e6, 5) for v in parts])
            print("任务跨度内按八线程均摊的中位 ms，首任务前、写入求盒、合并、任务间、末任务后",
                  [round(median(v) / 8e6, 5) for v in zip(*coverage, strict=True)])
