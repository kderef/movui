# Movui
---

### UI Design

When no task has been prepared (source and/or dest is not set):
+----------------------------------------+
|                                        |
|  Choose Source -> Choose Destination   |
|                                        |
+----------------------------------------+

When a task is prepared:
+----------------------------------------+
|                                        |
|  Source: /home/abc -> Destination: xyz |
|                  [START]               |
+----------------------------------------+

When the task is running
+----------------------------------------+
|                                        |
|  Source: /home/abc -> Destination: xyz |
|                  [STOP]                |
|  /home/abc/123  [#######........] 40%  |
|  /home/abc/1/bc [##.............]  5%  |
|                                        |
+----------------------------------------+
