-- A store of schema 4 with made-up usage, written out as it lay on the disk.
-- Release 0.38.9 booked into it first, and then the last build of schema 4
-- (b618ad57b), by its own code: totals and calls, a call restated, the log of
-- a count's processes, a double count taken out, a batch set aside, and the
-- end of a file that is still to be read. Not to be edited: what a test needs
-- otherwise it changes in its copy.
CREATE TABLE account (
            key BLOB PRIMARY KEY,
            session INTEGER NOT NULL REFERENCES session(id),
            model TEXT NOT NULL,
            began REAL NOT NULL,
            base_at REAL,
            own_at REAL NOT NULL,
            until REAL,
            level TEXT,
            unexplained TEXT,
            before_base TEXT
        ) WITHOUT ROWID;
CREATE TABLE bucket (
             session INTEGER NOT NULL REFERENCES session(id),
             start REAL NOT NULL,
             model TEXT NOT NULL,
             mode TEXT NOT NULL,
             tier INTEGER NOT NULL,
             tokens TEXT NOT NULL,
             count INTEGER NOT NULL,
             calls INTEGER NOT NULL,
             first_at REAL NOT NULL,
             last_at REAL NOT NULL,
             place TEXT NOT NULL,
             PRIMARY KEY (session, start, model, mode, tier)
         );
CREATE TABLE call (
             key BLOB PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             at REAL NOT NULL,
             tokens TEXT NOT NULL
         , model TEXT) WITHOUT ROWID;
CREATE TABLE correction (
            id INTEGER PRIMARY KEY,
            session INTEGER NOT NULL REFERENCES session(id),
            model TEXT NOT NULL,
            start REAL NOT NULL,
            tokens TEXT NOT NULL,
            first_at REAL NOT NULL,
            last_at REAL NOT NULL,
            calls INTEGER NOT NULL,
            decision TEXT NOT NULL
        );
CREATE TABLE event (
             event_id TEXT PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             occurred_at REAL NOT NULL,
             captured_at REAL NOT NULL,
             model TEXT NOT NULL,
             mode TEXT NOT NULL,
             tier INTEGER NOT NULL,
             place TEXT NOT NULL,
             tokens TEXT NOT NULL,
             calls INTEGER NOT NULL
         );
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE price (
             model TEXT NOT NULL,
             effective_from REAL NOT NULL,
             captured_at REAL NOT NULL,
             source TEXT NOT NULL,
             name TEXT,
             input REAL NOT NULL,
             output REAL NOT NULL,
             cache_read REAL,
             cache_write REAL,
             cache_write_1h REAL,
             modes TEXT NOT NULL,
             tiers TEXT NOT NULL,
             PRIMARY KEY (model, effective_from)
         ) WITHOUT ROWID;
CREATE TABLE run (
            session INTEGER NOT NULL REFERENCES session(id),
            began REAL NOT NULL,
            running REAL NOT NULL,
            ended REAL NOT NULL,
            until REAL,
            begun REAL,
            PRIMARY KEY (session, began, running)
        ) WITHOUT ROWID;
CREATE TABLE session (
             id INTEGER PRIMARY KEY,
             agent TEXT NOT NULL,
             session_id TEXT NOT NULL,
             first_seen REAL,
             UNIQUE (agent, session_id)
         );
CREATE TABLE set_aside (
            id INTEGER PRIMARY KEY,
            at REAL NOT NULL,
            reason TEXT NOT NULL,
            raw TEXT NOT NULL
        );
CREATE TABLE tally (
             key BLOB PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             began REAL NOT NULL,
             at REAL NOT NULL,
             tokens TEXT NOT NULL
         ) WITHOUT ROWID;
CREATE TABLE unread_end (
            session INTEGER PRIMARY KEY REFERENCES session(id),
            place TEXT NOT NULL,
            file TEXT
        );
CREATE INDEX call_by_session ON call (session, at);
CREATE INDEX call_by_session_model ON call (session, model, at);
CREATE INDEX call_by_time ON call (at);
CREATE INDEX event_by_session ON event (session, occurred_at);
CREATE INDEX event_by_time ON event (occurred_at);
CREATE INDEX tally_by_count ON tally (began, session);
INSERT INTO session VALUES (1, 'claude', 's', 4000000000000.0);
INSERT INTO session VALUES (2, 'codex', 'x', 4000000000000.0);
INSERT INTO account VALUES (X'F2A73C5E223E48AE0413500B0ED896AA', 1, 'anthropic/claude-haiku-4-5', 4000000000000.0, 4000000000000.0, 4000002160000.0, 4000002165000.0, NULL, NULL, NULL);
INSERT INTO account VALUES (X'F46DA86A8CF1958E890FF6C9E6E79872', 1, 'anthropic/claude-opus-5-5', 4000000000000.0, NULL, 4000003480000.0, 4000003485000.0, '{"input":25.0,"output":300.0,"cacheRead":30000.0,"writes":60.0,"hourLong":20.0,"reasoning":6.0}', '{"input":10.0,"output":15.0,"cacheRead":1500.0,"writes":0.0,"hourLong":0.0,"reasoning":0.0}', '{"input":7.0,"output":30.0,"cacheRead":4000.0,"writes":0.0,"hourLong":0.0,"reasoning":0.0}');
INSERT INTO bucket VALUES (1, 3999999600000.0, 'anthropic/claude-haiku-4-5', '', 0, '{"input":1.0,"output":18.0,"cacheRead":700.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":736.0}', 1, 1, 4000000120000.0, 4000000120000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}');
INSERT INTO bucket VALUES (1, 3999999600000.0, 'anthropic/claude-opus-5-5', '', 0, '{"input":10.0,"output":130.0,"cacheRead":9000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":9155.0}', 2, 1, 4000000060000.0, 4000000180000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}');
INSERT INTO bucket VALUES (1, 4000001400000.0, 'anthropic/claude-haiku-4-5', '', 0, '{"output":5.0,"cacheRead":100.0,"total":105.0}', 1, 0, 4000002160000.0, 4000002160000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}');
INSERT INTO bucket VALUES (1, 4000001400000.0, 'anthropic/claude-opus-5-5', '', 0, '{"input":10.0,"output":130.0,"cacheRead":13000.0,"cacheWrite":20.0,"cacheWrite1h":10.0,"reasoning":3.0,"total":13170.0}', 3, 2, 4000001860000.0, 4000002100000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}');
INSERT INTO bucket VALUES (1, 4000002300000.0, 'anthropic/claude-opus-5-5', '', 0, '{"input":1.0,"output":30.0,"cacheRead":7000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":7046.0}', 1, 1, 4000003000000.0, 4000003000000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}');
INSERT INTO bucket VALUES (1, 4000003200000.0, 'anthropic/claude-opus-5-5', '', 0, '{"input":4.0,"output":10.0,"cacheRead":1000.0,"total":1014.0}', 1, 0, 4000003480000.0, 4000003480000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}');
INSERT INTO bucket VALUES (2, 4000000500000.0, 'openai/gpt-6.1-sol', '', 0, '{"input":400.0,"output":7.0,"cacheRead":90000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":90422.0}', 1, 1, 4000001200000.0, 4000001200000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}');
INSERT INTO bucket VALUES (2, 4000003200000.0, 'openai/gpt-6.1-sol', '', 0, '{"input":100.0,"output":9.0,"cacheRead":1000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":1124.0}', 1, 1, 4000003900000.0, 4000003900000.0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}');
INSERT INTO call VALUES (X'BCD77701009DA25EA1BB5DF2DD61DCA5', 2, 4000003900000.0, '{"input":100.0,"output":9.0,"cacheRead":1000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":1124.0}', 'openai/gpt-6.1-sol');
INSERT INTO call VALUES (X'BCD77C01009DAADDA522EEC50718051B', 2, 4000001200000.0, '{"input":400.0,"output":7.0,"cacheRead":90000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":90422.0}', 'openai/gpt-6.1-sol');
INSERT INTO call VALUES (X'D3D683098860B270195E1FD76C7A8D6A', 1, 4000001980000.0, '{"input":2.0,"output":75.0,"cacheRead":6500.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":6592.0}', 'anthropic/claude-opus-5-5');
INSERT INTO call VALUES (X'D3D684098860B4231A0C6FFF695798F7', 1, 4000001860000.0, '{"input":2.0,"output":50.0,"cacheRead":6000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":6067.0}', 'anthropic/claude-opus-5-5');
INSERT INTO call VALUES (X'D3D687098860B93C16A4DF37EEC65EB1', 1, 4000000060000.0, '{"input":3.0,"output":100.0,"cacheRead":5000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":5118.0}', 'anthropic/claude-opus-5-5');
INSERT INTO call VALUES (X'D3D68A098860BE5518AFCFAF569E7DD8', 1, 4000000120000.0, '{"input":1.0,"output":20.0,"cacheRead":700.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":736.0}', 'anthropic/claude-haiku-4-5');
INSERT INTO call VALUES (X'F4520C044F74C10B1D50CE7762CADCC8', 1, 4000003000000.0, '{"input":1.0,"output":30.0,"cacheRead":7000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":7046.0}', 'anthropic/claude-opus-5-5');
INSERT INTO correction VALUES (1, 1, 'anthropic/claude-haiku-4-5', 3999999600000.0, '{"output":2.0}', 4000000120000.0, 4000000180000.0, 1, 'applied');
INSERT INTO event VALUES ('call-bcd77701009da25ea1bb5df2dd61dca5-8b3e899dbd3d77832989d9279fe6c74b', 2, 4000003900000.0, 4000004200000.0, 'openai/gpt-6.1-sol', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}', '{"input":100.0,"output":9.0,"cacheRead":1000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":1124.0}', 1);
INSERT INTO event VALUES ('call-bcd77c01009daadda522eec50718051b-049c7e21e344cb8b26f046c7bd5e5b86', 2, 4000001200000.0, 4000001260000.0, 'openai/gpt-6.1-sol', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}', '{"input":400.0,"output":7.0,"cacheRead":90000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":90422.0}', 1);
INSERT INTO event VALUES ('call-d3d683098860b270195e1fd76c7a8d6a-72094bba2df00a3bda26c4ceaed5f0ef', 1, 4000001980000.0, 4000002400000.0, 'anthropic/claude-opus-5-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}', '{"input":2.0,"output":60.25,"cacheRead":6500.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":6577.25}', 1);
INSERT INTO event VALUES ('call-d3d684098860b4231a0c6fff695798f7-172c0c12e76d4881fb0324d19708d5b3', 1, 4000001860000.0, 4000002400000.0, 'anthropic/claude-opus-5-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}', '{"input":2.0,"output":50.0,"cacheRead":6000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":6067.0}', 1);
INSERT INTO event VALUES ('call-d3d687098860b93c16a4df37eec65eb1-0513782e6738d0a722565640055bfd2d', 1, 4000000060000.0, 4000001260000.0, 'anthropic/claude-opus-5-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}', '{"input":3.0,"output":100.0,"cacheRead":5000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":5118.0}', 1);
INSERT INTO event VALUES ('call-d3d68a098860be5518afcfaf569e7dd8-d5d459f5caafe1adfe46edc97dee4d80', 1, 4000000120000.0, 4000001260000.0, 'anthropic/claude-haiku-4-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}', '{"input":1.0,"output":20.0,"cacheRead":700.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":736.0}', 1);
INSERT INTO event VALUES ('call-f4520c044f74c10b1d50ce7762cadcc8-925d25bd43cc450d853b34300bd26acf', 1, 4000003000000.0, 4000003600000.0, 'anthropic/claude-opus-5-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}', '{"input":1.0,"output":30.0,"cacheRead":7000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":7046.0}', 1);
INSERT INTO event VALUES ('tally-f2a73c5e223e48ae0413500b0ed896aa-3f04df25b8543fc53a07c02906e5f215', 1, 4000002160000.0, 4000002460000.0, 'anthropic/claude-haiku-4-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}', '{"output":5.0,"cacheRead":100.0,"total":105.0}', 0);
INSERT INTO event VALUES ('tally-f46da86a8cf1958e890ff6c9e6e79872-04ed4e037da6d5e811b7ffec96cc60bc', 1, 4000000180000.0, 4000001260000.0, 'anthropic/claude-opus-5-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}', '{"input":7.0,"output":30.0,"cacheRead":4000.0,"total":4037.0}', 0);
INSERT INTO event VALUES ('tally-f46da86a8cf1958e890ff6c9e6e79872-0e0287514181413bcf5f9cccc2d8e365', 1, 4000003480000.0, 4000003600000.0, 'anthropic/claude-opus-5-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}', '{"input":4.0,"output":10.0,"cacheRead":1000.0,"total":1014.0}', 0);
INSERT INTO event VALUES ('tally-f46da86a8cf1958e890ff6c9e6e79872-4c69e097801eea5e3b1004b453356f4e', 1, 4000002100000.0, 4000002400000.0, 'anthropic/claude-opus-5-5', '', 0, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2","team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}}', '{"input":6.0,"output":19.75,"cacheRead":500.0,"total":525.75}', 0);
INSERT INTO meta VALUES ('ledger.count_sum', '11');
INSERT INTO meta VALUES ('ledger.revision', '8');
INSERT INTO meta VALUES ('per_model_since', '4000000000000');
INSERT INTO meta VALUES ('tallies_since', '4000000000000');
INSERT INTO run VALUES (1, 4000000000000.0, 2100000.0, 4000002100000.0, 4000002105000.0, 4000000000010.0);
INSERT INTO run VALUES (1, 4000000000000.0, 2160000.0, 4000002160000.0, 4000002165000.0, 4000002100000.0);
INSERT INTO run VALUES (1, 4000000000000.0, 3480000.0, 4000003480000.0, 4000003485000.0, 4000002160000.0);
INSERT INTO set_aside VALUES (1, 1797981968051.0, 'batch', '{"agent":"claude","session":"s","place":{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-2","paneName":"pane-2"},"captured_at":4000004260000.0,"calls":[{"id":"aside","at":4000004200000.0,"provider":"anthropic","model":"claude-opus-5-5","mode":null,"tokens":{"input":1.0,"cacheRead":1.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"output":1.0,"reasoning":1.5},"tally":null}]}');
INSERT INTO tally VALUES (X'F2A73C5E223E48AE0413500B0ED896AA', 1, 4000000000000.0, 4000002160000.0, '{"input":1.0,"output":25.0,"cacheRead":800.0,"cacheWrite":15.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":841.0}');
INSERT INTO tally VALUES (X'F46DA86A8CF1958E890FF6C9E6E79872', 1, 4000000000000.0, 4000003480000.0, '{"input":25.0,"output":300.0,"cacheRead":30000.0,"cacheWrite":15.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":30340.0}');
INSERT INTO unread_end VALUES (1, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-1","paneName":"pane-1"}', NULL);
INSERT INTO unread_end VALUES (2, '{"workspaceId":"ws","workspaceName":"Workspace","workspaceCwd":"/w","paneId":"pane-3","paneName":"pane-3"}', '/x.jsonl');
PRAGMA user_version = 4;
