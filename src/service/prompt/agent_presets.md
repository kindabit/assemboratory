{% if agent_presets %}
以下是当前已有的预设

{% for preset in agent_presets %}
## {{ preset.name }}

{{ preset.description }}

{% endfor %}
{% else %}
当前没有可用的智能体预设，如果需要，可以向用户主动提出，或者在用户告知后通过 list_agent_presets 工具查询
{% endif %}