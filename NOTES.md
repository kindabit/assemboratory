agent_actor
启动时自动恢复

# 功能清单

agent_preset 管理 # 已完成
agent 管理
    - 创建 agent # 已完成
    - message_agent ：插入 inbox -> 尝试启动 agent_actor
        配套： agent_event_hub 、 agent_command_hub 、 server_event_hub 以及相关锁对象

注： 5 个锁对象：
1. secret_store 锁
2. agent_event_hub 锁
3. agent_command_hub 锁
4. server_event_hub 锁
5. agent 锁（跨事务操作）
